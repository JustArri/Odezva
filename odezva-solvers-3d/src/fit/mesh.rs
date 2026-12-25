//! The mesher: a base grid graded as CST's and `fdtd_3d`'s are, by lines
//! per wavelength with lines at objects' bounds, and either fine lines
//! carried through the whole domain where a small feature needs them, as a
//! plain rectilinear grid must, or boxes refined by a ratio around the
//! feature, nested as deep as it needs.

use super::{
    C0,
    scene::{Fill, Scene},
};
use odezva_fdtd::grid::{LineSettings, Target, mesh_lines};

#[derive(Debug, Clone)]
pub struct MeshSettings {
    /// Hz.
    pub f_max: f64,
    pub lines_per_wavelength: f64,
    /// Cells across what a base cell cannot resolve: an object's extent,
    /// or a gap between it and a facing surface, shorter than a base cell.
    pub cells_per_feature: f64,
    pub max_grading: f64,
    /// Refinement boxes; `None`, fine lines through the whole domain.
    pub subgrid: Option<Subgrid>,
}

#[derive(Debug, Clone, Copy)]
pub struct Subgrid {
    /// Fine cells per coarse cell along each axis.
    pub ratio: usize,
    /// Parent cells around a box's contents.
    pub margin: usize,
}

impl Default for MeshSettings {
    fn default() -> Self {
        Self {
            f_max: 10e9,
            lines_per_wavelength: 15.0,
            cells_per_feature: 4.0,
            max_grading: 1.5,
            subgrid: None,
        }
    }
}

/// A rectilinear block of cells: the base grid, or a box refining cells of
/// its parent.
#[derive(Debug, Clone)]
pub struct Block {
    pub lines: [Vec<f64>; 3],
    pub parent: Option<usize>,
    /// The parent's cell at the box's lower corner.
    pub origin: [usize; 3],
    /// The parent's cells the box covers along each axis.
    pub extent: [usize; 3],
    /// Cells per parent cell along each axis, 1 where it is not refined.
    pub ratio: [usize; 3],
    pub children: Vec<usize>,
    pub level: usize,
}

impl Block {
    pub fn cells(&self, axis: usize) -> usize {
        self.lines[axis].len() - 1
    }

    pub fn cell_count(&self) -> usize {
        (0..3).map(|a| self.cells(a)).product()
    }

    pub fn step(&self, axis: usize, cell: usize) -> f64 {
        self.lines[axis][cell + 1] - self.lines[axis][cell]
    }
}

#[derive(Debug, Clone)]
pub struct Mesh {
    pub blocks: Vec<Block>,
    pub min: [f64; 3],
    pub max: [f64; 3],
}

/// A region needing cells no larger than `sizes` along each axis
/// (infinite along one it does not refine).
#[derive(Debug, Clone, Copy)]
struct Feature {
    min: [f64; 3],
    max: [f64; 3],
    sizes: [f64; 3],
    object: usize,
    /// A gap at the end of an object that is itself a feature: refined
    /// within the object's boxes, after them.
    within: bool,
}

const TOLERANCE: f64 = 1e-12;

impl Mesh {
    /// Uniform cells no larger than `step`: a reference.
    pub fn uniform(scene: &Scene, step: f64) -> Self {
        let lines = std::array::from_fn(|a| {
            let length = scene.max[a] - scene.min[a];
            let count = (length / step - 1e-9).ceil().max(1.0) as usize;
            (0..=count)
                .map(|k| scene.min[a] + length * k as f64 / count as f64)
                .collect()
        });
        Self::single(scene, lines)
    }

    fn single(scene: &Scene, lines: [Vec<f64>; 3]) -> Self {
        Self {
            blocks: vec![Block {
                lines,
                parent: None,
                origin: [0; 3],
                extent: [0; 3],
                ratio: [1; 3],
                children: Vec::new(),
                level: 0,
            }],
            min: scene.min,
            max: scene.max,
        }
    }

    pub fn build(scene: &Scene, settings: &MeshSettings) -> Result<Self, String> {
        let step = C0 / settings.f_max / settings.lines_per_wavelength;
        let features = features(scene, step, settings.cells_per_feature);
        let featured = |index: usize| features.iter().any(|feature| feature.object == index);
        let smallest = features.iter().flat_map(|f| f.sizes).fold(step, f64::min);
        let lines: [Vec<f64>; 3] = std::array::from_fn(|a| {
            let mut breakpoints = Vec::new();
            let mut targets = Vec::new();
            for (index, object) in scene.objects.iter().enumerate() {
                let (lo, hi) = object.shape.bounds();
                // With boxes, a small object's bounds are lines of its box,
                // not of the base grid.
                if settings.subgrid.is_none() || !featured(index) {
                    breakpoints.extend([lo[a], hi[a]]);
                }
                if let Fill::Dielectric { eps_r, .. } = object.fill {
                    targets.push(Target {
                        start: lo[a],
                        end: hi[a],
                        size: step / eps_r.sqrt(),
                    });
                }
            }
            targets.push(Target {
                start: scene.min[a],
                end: scene.max[a],
                size: step,
            });
            if settings.subgrid.is_none() {
                for feature in features.iter().filter(|f| f.sizes[a].is_finite()) {
                    targets.push(Target {
                        start: feature.min[a],
                        end: feature.max[a],
                        size: feature.sizes[a],
                    });
                }
            }
            let floor = match settings.subgrid {
                None => smallest / 2.0,
                Some(_) => step / 8.0,
            };
            mesh_lines(
                (scene.min[a], scene.max[a]),
                &breakpoints,
                &[],
                &targets,
                &LineSettings {
                    min_cell_size: floor,
                    max_grading: settings.max_grading,
                },
            )
            .expect("the scene has a length along every axis")
        });
        let mut mesh = Self::single(scene, lines);
        if let Some(subgrid) = settings.subgrid {
            mesh.refine(scene, &features, step, subgrid)?;
        }
        Ok(mesh)
    }

    /// Adds the boxes the features need, level by level. Each feature
    /// is a chain of boxes, one per level, each refining the axes the
    /// feature still needs finer by the ratio, the deepest around the
    /// feature and each shallower one around the next with a margin of its
    /// parent's cells; a gap at an object's end continues its object's
    /// chain. Boxes of a level that come close are merged, refining the
    /// axes either refines.
    fn refine(
        &mut self,
        scene: &Scene,
        features: &[Feature],
        step: f64,
        subgrid: Subgrid,
    ) -> Result<(), String> {
        let ratio = subgrid.ratio.max(2);
        let r = ratio as f64;
        type Boxed = ([f64; 3], [f64; 3], [bool; 3]);
        let mut levels: Vec<Vec<Boxed>> = Vec::new();
        let counts = |feature: &Feature| -> [usize; 3] {
            feature.sizes.map(|size| {
                if size.is_finite() && size < step * (1.0 - 1e-9) {
                    ((step / size).ln() / r.ln() - 1e-9).ceil().max(1.0) as usize
                } else {
                    0
                }
            })
        };
        for feature in features {
            let count = counts(feature);
            let length = count.into_iter().max().unwrap_or(0);
            let before = if feature.within {
                features
                    .iter()
                    .find(|f| f.object == feature.object && !f.within)
                    .map(counts)
                    .unwrap_or([0; 3])
            } else {
                [0; 3]
            };
            let start = before.into_iter().max().unwrap_or(0);
            let (mut lo, mut hi) = (feature.min, feature.max);
            for level in (0..length).rev() {
                let mask: [bool; 3] = std::array::from_fn(|a| level < count[a]);
                for a in 0..3 {
                    // The parent's cells along a at this level.
                    let done = before[a] + level.min(count[a]);
                    let grow = subgrid.margin as f64 * step / r.powi(done as i32);
                    lo[a] = (lo[a] - grow).max(scene.min[a]);
                    hi[a] = (hi[a] + grow).min(scene.max[a]);
                }
                let at = start + level;
                if levels.len() <= at {
                    levels.resize(at + 1, Vec::new());
                }
                levels[at].push((lo, hi, mask));
            }
        }
        for (index, level) in levels.iter_mut().enumerate() {
            merge(level, 1.5 * step / r.powi(index as i32));
        }
        let mut parents: Vec<usize> = vec![0];
        for level in &levels {
            let mut made = Vec::new();
            for &(lo, hi, mask) in level {
                let center: [f64; 3] = std::array::from_fn(|a| (lo[a] + hi[a]) / 2.0);
                let parent = *parents
                    .iter()
                    .find(|&&p| {
                        let block = &self.blocks[p];
                        (0..3).all(|a| {
                            center[a] >= block.lines[a][0]
                                && center[a] <= *block.lines[a].last().unwrap()
                        })
                    })
                    .ok_or("a box lies outside the boxes of the level above it")?;
                let ratios = mask.map(|refined| if refined { ratio } else { 1 });
                made.push(self.add_box(scene, parent, lo, hi, ratios)?);
            }
            parents = made;
        }
        Ok(())
    }

    /// Refines the cells of block `parent` within `lo`..`hi` by `ratio`,
    /// snapped outward to its lines; the new block's index.
    pub fn add_box(
        &mut self,
        scene: &Scene,
        parent: usize,
        lo: [f64; 3],
        hi: [f64; 3],
        ratio: [usize; 3],
    ) -> Result<usize, String> {
        let block = &self.blocks[parent];
        let mut origin = [0; 3];
        let mut extent = [0; 3];
        let mut lines: [Vec<f64>; 3] = Default::default();
        for a in 0..3 {
            let parent_lines = &block.lines[a];
            let last = parent_lines.len() - 1;
            let mut start = parent_lines
                .iter()
                .rposition(|&x| x <= lo[a] + TOLERANCE)
                .unwrap_or(0);
            let mut end = parent_lines
                .iter()
                .position(|&x| x >= hi[a] - TOLERANCE)
                .unwrap_or(last);
            // One parent cell between the box and its parent's surface,
            // unless that surface is the domain's wall; a box that would
            // leave one cell before a wall goes to it.
            let wall = |x: f64| {
                (x - scene.min[a]).abs() < TOLERANCE || (x - scene.max[a]).abs() < TOLERANCE
            };
            if start <= 1 {
                start = if wall(parent_lines[0]) { 0 } else { 1 };
            }
            if end + 1 >= last {
                end = if wall(parent_lines[last]) {
                    last
                } else {
                    last - 1
                };
            }
            if end <= start {
                return Err("a box has no room inside its parent".into());
            }
            origin[a] = start;
            extent[a] = end - start;
            let fixpoints: Vec<f64> = scene
                .objects
                .iter()
                .flat_map(|object| {
                    let (lo, hi) = object.shape.bounds();
                    [lo[a], hi[a]]
                })
                .collect();
            lines[a] = subdivide(&parent_lines[start..=end], ratio[a], &fixpoints);
        }
        let level = block.level + 1;
        let index = self.blocks.len();
        self.blocks[parent].children.push(index);
        self.blocks.push(Block {
            lines,
            parent: Some(parent),
            origin,
            extent,
            ratio,
            children: Vec::new(),
            level,
        });
        Ok(index)
    }

    /// Cells not refined further: the ones the solver steps.
    pub fn active_cells(&self) -> usize {
        self.blocks
            .iter()
            .map(|block| {
                let covered: usize = block
                    .children
                    .iter()
                    .map(|&child| self.blocks[child].extent.iter().product::<usize>())
                    .sum();
                block.cell_count() - covered
            })
            .sum()
    }

    pub fn smallest_step(&self) -> f64 {
        self.blocks
            .iter()
            .flat_map(|block| {
                block
                    .lines
                    .iter()
                    .flat_map(|lines| lines.windows(2).map(|pair| pair[1] - pair[0]))
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub fn describe(&self) -> String {
        let blocks: Vec<String> = self
            .blocks
            .iter()
            .map(|block| {
                let refined: String = (0..3)
                    .filter(|&a| block.ratio[a] > 1)
                    .map(|a| ['x', 'y', 'z'][a])
                    .collect();
                format!(
                    "L{}{} {}×{}×{}",
                    block.level,
                    if refined.is_empty() {
                        String::new()
                    } else {
                        format!("({refined})")
                    },
                    block.cells(0),
                    block.cells(1),
                    block.cells(2)
                )
            })
            .collect();
        format!(
            "{} active cells, smallest {:.3} mm [{}]",
            self.active_cells(),
            self.smallest_step() * 1e3,
            blocks.join(", ")
        )
    }
}

/// The objects too thin for the base cells along some axis, and the gaps
/// narrower than a base cell between an object and a facing surface.
fn features(scene: &Scene, step: f64, cells_per_feature: f64) -> Vec<Feature> {
    let bounds: Vec<_> = scene.objects.iter().map(|o| o.shape.bounds()).collect();
    let overlap = |i: usize, j: usize, a: usize| {
        (0..3).filter(|&b| b != a).all(|b| {
            bounds[i].0[b] < bounds[j].1[b] - TOLERANCE
                && bounds[j].0[b] < bounds[i].1[b] - TOLERANCE
        })
    };
    // Only what a base cell cannot resolve: shorter than one.
    let fine = |length: f64| {
        if length < step * (1.0 - 1e-9) {
            length / cells_per_feature
        } else {
            f64::INFINITY
        }
    };
    let mut features = Vec::new();
    for (i, &(lo, hi)) in bounds.iter().enumerate() {
        let sizes: [f64; 3] = std::array::from_fn(|a| fine(hi[a] - lo[a]));
        let thin = sizes.iter().any(|s| s.is_finite());
        if thin {
            features.push(Feature {
                min: lo,
                max: hi,
                sizes,
                object: i,
                within: false,
            });
        }
        for a in 0..3 {
            let below = bounds
                .iter()
                .enumerate()
                .filter(|&(j, other)| j != i && other.1[a] <= lo[a] + TOLERANCE && overlap(i, j, a))
                .map(|(_, other)| other.1[a])
                .fold(scene.min[a], f64::max);
            let above = bounds
                .iter()
                .enumerate()
                .filter(|&(j, other)| j != i && other.0[a] >= hi[a] - TOLERANCE && overlap(i, j, a))
                .map(|(_, other)| other.0[a])
                .fold(scene.max[a], f64::min);
            for (from, to) in [(below, lo[a]), (hi[a], above)] {
                let gap = to - from;
                if gap > TOLERANCE && fine(gap).is_finite() {
                    let (mut min, mut max) = (lo, hi);
                    min[a] = from;
                    max[a] = to;
                    let mut sizes = [f64::INFINITY; 3];
                    sizes[a] = fine(gap);
                    features.push(Feature {
                        min,
                        max,
                        sizes,
                        object: i,
                        within: thin,
                    });
                }
            }
        }
    }
    features
}

/// Merges boxes closer than `gap`, until none are, refining the axes
/// either refines.
fn merge(boxes: &mut Vec<([f64; 3], [f64; 3], [bool; 3])>, gap: f64) {
    loop {
        let mut merged = false;
        'search: for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (boxes[i], boxes[j]);
                if (0..3).all(|k| a.0[k] < b.1[k] + gap && b.0[k] < a.1[k] + gap) {
                    boxes[i] = (
                        std::array::from_fn(|k| a.0[k].min(b.0[k])),
                        std::array::from_fn(|k| a.1[k].max(b.1[k])),
                        std::array::from_fn(|k| a.2[k] || b.2[k]),
                    );
                    boxes.swap_remove(j);
                    merged = true;
                    break 'search;
                }
            }
        }
        if !merged {
            return;
        }
    }
}

/// Each parent cell in `ratio` cells. Where a fixpoint falls inside one,
/// it becomes a line, the other lines spread evenly on its two sides as
/// the smallest cell is largest; not if that cell would be under half the
/// even step, which would halve the time step.
fn subdivide(parent: &[f64], ratio: usize, fixpoints: &[f64]) -> Vec<f64> {
    let mut lines = vec![parent[0]];
    for pair in parent.windows(2) {
        let (x0, x1) = (pair[0], pair[1]);
        let h = (x1 - x0) / ratio as f64;
        let even = |lines: &mut Vec<f64>, from: f64, to: f64, count: usize| {
            for k in 1..=count {
                lines.push(from + (to - from) * k as f64 / count as f64);
            }
        };
        // The fixpoint nearest the cell's middle, and the best split there.
        let best = fixpoints
            .iter()
            .filter(|&&f| f > x0 + TOLERANCE && f < x1 - TOLERANCE)
            .flat_map(|&f| {
                (1..ratio).map(move |below| {
                    let smallest = ((f - x0) / below as f64).min((x1 - f) / (ratio - below) as f64);
                    (f, below, smallest)
                })
            })
            .filter(|&(_, _, smallest)| smallest >= 0.5 * h - TOLERANCE)
            .max_by(|a, b| a.2.total_cmp(&b.2));
        match best {
            Some((f, below, _)) => {
                even(&mut lines, x0, f, below);
                even(&mut lines, f, x1, ratio - below);
            }
            None => even(&mut lines, x0, x1, ratio),
        }
    }
    lines
}
