//! The 1D Yee grid: nodes carry E, cells between them carry H.
//!
//! The mesh is non-uniform. Breakpoints sit on the domain ends, object
//! edges and lumped elements, so material interfaces and elements fall on
//! nodes; each segment between them
//! gets uniform cells no longer than its shortest wavelength divided by
//! `cells_per_wavelength`. Open faces get a graded PML backed by a
//! conductor.

use super::medium::Medium;
use crate::data::domain::Boundary;

/// PML cells per open face.
pub(super) const PML_CELLS: usize = 20;
/// The PML's reflection at normal incidence, in theory.
const PML_REFLECTION: f64 = 1e-8;
/// The polynomial grading of the PML conductivity.
const PML_ORDER: i32 = 3;
/// The fraction of the stability limit used as time step.
pub(super) const COURANT: f64 = 0.95;

/// How a grid end treats the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    /// E = 0: an electric wall, or the conductor behind a PML.
    Electric,
    /// H = 0 at the wall.
    Magnetic,
    /// The last node is the first node.
    Periodic,
}

/// A medium for every point of the extent.
pub(super) struct Layout<'a> {
    pub start: f64,
    pub end: f64,
    /// `(start, end, medium)` of each object, in the model's order: the last
    /// that contains a point wins it.
    pub objects: &'a [(f64, f64, Medium)],
    /// Lumped elements' positions, which need nodes.
    pub sheets: &'a [f64],
    pub background: Medium,
}

impl Layout<'_> {
    fn medium_at(&self, z: f64) -> Medium {
        self.objects
            .iter()
            .rev()
            .find(|(start, end, _)| *start <= z && z <= *end)
            .map_or(self.background, |(_, _, medium)| *medium)
    }
}

pub(super) struct MeshSettings {
    pub cells_per_wavelength: f64,
    pub min_cell_size: f64,
    /// The highest frequency to resolve, Hz.
    pub max_frequency: f64,
}

pub(super) struct Grid {
    /// Node positions, m.
    pub x: Vec<f64>,
    /// Cell lengths, m.
    pub h: Vec<f64>,
    pub cells: Vec<Medium>,
    /// The nodes at the extent's start and end.
    pub first: usize,
    pub last: usize,
    pub low: End,
    pub high: End,
    pub dt: f64,
    /// Effective node properties: averaged over the adjacent cells.
    pub node_eps: Vec<f64>,
    pub node_pec: Vec<bool>,
    /// E update: `E = ca E - cb (H_right - H_left)`.
    pub ca: Vec<f64>,
    pub cb: Vec<f64>,
    /// H update: `H = da H - db (E_right - E_left)`.
    pub da: Vec<f64>,
    pub db: Vec<f64>,
    /// Lengths each node stands for, m.
    pub dual: Vec<f64>,
}

impl Grid {
    /// The grid of `layout`, its time step at most `dt` when given.
    pub fn build(
        layout: &Layout,
        mesh: &MeshSettings,
        boundaries: (Boundary, Boundary),
        dt: Option<f64>,
    ) -> Result<Self, String> {
        let (mut x, mut cells) = mesh_extent(layout, mesh);
        let low_pml = boundaries.0 == Boundary::Open;
        let high_pml = boundaries.1 == Boundary::Open;

        // PMLs: extra cells outside the extent, as long as the boundary cell
        // and in its medium.
        let low_cell = (x[1] - x[0], cells[0]);
        let high_cell = (x[x.len() - 1] - x[x.len() - 2], cells[cells.len() - 1]);
        let mut first = 0;
        if low_pml {
            for _ in 0..PML_CELLS {
                x.insert(0, x[0] - low_cell.0);
                cells.insert(0, low_cell.1);
            }
            first = PML_CELLS;
        }
        let last = x.len() - 1;
        if high_pml {
            for _ in 0..PML_CELLS {
                x.push(x[x.len() - 1] + high_cell.0);
                cells.push(high_cell.1);
            }
        }
        let h: Vec<f64> = x.windows(2).map(|pair| pair[1] - pair[0]).collect();

        // The PML conductivity grows with the distance into the layer.
        let low_profile = pml_profile(low_cell.0, low_cell.1);
        let high_profile = pml_profile(high_cell.0, high_cell.1);
        let (z_start, z_end) = (x[first], x[last]);
        let pml_sigma = |z: f64| {
            if low_pml && z < z_start {
                low_profile(z_start - z)
            } else if high_pml && z > z_end {
                high_profile(z - z_end)
            } else {
                0.0
            }
        };
        let extra_sigma_nodes: Vec<f64> = x.iter().map(|&z| pml_sigma(z)).collect();
        let extra_sigma_cells: Vec<f64> = x
            .windows(2)
            .map(|pair| pml_sigma((pair[0] + pair[1]) / 2.0))
            .collect();

        let end = |boundary| match boundary {
            Boundary::Open | Boundary::Electric => End::Electric,
            Boundary::Magnetic => End::Magnetic,
            Boundary::Periodic => End::Periodic,
        };
        let (low, high) = (end(boundaries.0), end(boundaries.1));
        if (low == End::Periodic) != (high == End::Periodic) {
            return Err("periodic boundaries must pair both faces".into());
        }

        // Effective node properties.
        let nodes = x.len();
        let cell_count = h.len();
        let mut node_eps = vec![0.0; nodes];
        let mut node_sigma = vec![0.0; nodes];
        let mut node_pec = vec![false; nodes];
        let mut dual = vec![0.0; nodes];
        for i in 0..nodes {
            let left = match i {
                0 if low == End::Periodic => Some(cell_count - 1),
                0 => None,
                _ => Some(i - 1),
            };
            let right = (i < cell_count).then_some(i);
            let all: Vec<usize> = left.into_iter().chain(right).collect();
            // A lossy metal's face sees only the side away from it; its
            // surface current stands for the metal.
            let open: Vec<usize> = all.iter().copied().filter(|&j| !cells[j].metal).collect();
            node_pec[i] = open.is_empty() || open.iter().any(|&j| cells[j].pec);
            let sides = if node_pec[i] { all } else { open };
            let length: f64 = sides.iter().map(|&j| h[j]).sum();
            node_eps[i] = sides.iter().map(|&j| h[j] * cells[j].eps).sum::<f64>() / length;
            node_sigma[i] = sides.iter().map(|&j| h[j] * cells[j].sigma).sum::<f64>() / length
                + extra_sigma_nodes[i];
            dual[i] = length / 2.0;
        }
        if low == End::Electric {
            node_pec[0] = true;
        }
        if high == End::Electric {
            node_pec[nodes - 1] = true;
        }

        // The stability limit: dt ≤ 2/ω_max, with ω_max² bounded by the
        // largest Gershgorin row sum of the E-to-E update operator,
        // 2/(ε_i d_i) · Σ 1/(μ_j h_j) over the node's cells, plus the
        // square of the highest natural frequency of its dispersion. On a
        // uniform, non-dispersive grid this is exactly the Courant limit
        // h/c. ε and μ are the smallest a material takes.
        let mut max_row: f64 = 0.0;
        for i in 0..nodes {
            if node_pec[i] {
                continue;
            }
            let left = match i {
                0 if low == End::Periodic => Some(cell_count - 1),
                0 => None,
                _ => Some(i - 1),
            };
            let right = (i < cell_count).then_some(i);
            let sides = || left.into_iter().chain(right).filter(|&j| !cells[j].pec);
            let coupling: f64 = sides().map(|j| 1.0 / (cells[j].mu * h[j])).sum();
            // Dispersion adds its own oscillations.
            let natural = sides().map(|j| cells[j].natural).fold(0.0, f64::max);
            max_row = max_row.max(2.0 * coupling / (node_eps[i] * dual[i]) + natural);
        }
        if max_row == 0.0 {
            return Err("the whole domain is a perfect conductor".into());
        }
        let stable = COURANT * 2.0 / max_row.sqrt();
        let dt = dt.map_or(stable, |dt| dt.min(stable));

        let mut ca = vec![0.0; nodes];
        let mut cb = vec![0.0; nodes];
        for i in 0..nodes {
            let loss = node_sigma[i] * dt / (2.0 * node_eps[i]);
            ca[i] = (1.0 - loss) / (1.0 + loss);
            cb[i] = dt / node_eps[i] / (1.0 + loss) / dual[i];
        }
        let mut da = vec![0.0; cell_count];
        let mut db = vec![0.0; cell_count];
        for j in 0..cell_count {
            let medium = cells[j];
            // H stays 0 inside a lossy metal, whose faces' E is not 0.
            if medium.metal {
                continue;
            }
            let sigma_m = medium.sigma_m + extra_sigma_cells[j] * medium.mu / medium.eps;
            let loss = sigma_m * dt / (2.0 * medium.mu);
            da[j] = (1.0 - loss) / (1.0 + loss);
            db[j] = dt / medium.mu / (1.0 + loss) / h[j];
        }

        Ok(Self {
            x,
            h,
            cells,
            first,
            last,
            low,
            high,
            dt,
            node_eps,
            node_pec,
            ca,
            cb,
            da,
            db,
            dual,
        })
    }

    pub fn nodes(&self) -> usize {
        self.x.len()
    }

    /// The conductivity of the material at node `i`, without the PML's.
    pub fn node_sigma_material(&self, i: usize) -> f64 {
        let sides = [i.checked_sub(1), (i < self.h.len()).then_some(i)];
        let (weighted, length) = sides
            .into_iter()
            .flatten()
            .filter(|&j| !self.cells[j].metal)
            .fold((0.0, 0.0), |(weighted, length), j| {
                (
                    weighted + self.h[j] * self.cells[j].sigma,
                    length + self.h[j],
                )
            });
        if self.node_pec[i] {
            0.0
        } else {
            weighted / length
        }
    }

    /// The center of cell `j`.
    pub fn center(&self, j: usize) -> f64 {
        (self.x[j] + self.x[j + 1]) / 2.0
    }
}

/// The extent's nodes, and a medium per cell.
fn mesh_extent(layout: &Layout, mesh: &MeshSettings) -> (Vec<f64>, Vec<Medium>) {
    let mut breaks: Vec<f64> = layout
        .objects
        .iter()
        .flat_map(|(start, end, _)| [*start, *end])
        .chain(layout.sheets.iter().copied())
        .filter(|z| *z > layout.start && *z < layout.end)
        .collect();
    breaks.sort_by(f64::total_cmp);

    // Keep the ends; drop breakpoints closer than the minimum cell size to
    // the last kept one (the end wins over an inner one).
    let mut kept = vec![layout.start];
    for z in breaks {
        if z - kept[kept.len() - 1] >= mesh.min_cell_size {
            kept.push(z);
        }
    }
    if layout.end - kept[kept.len() - 1] < mesh.min_cell_size && kept.len() > 1 {
        kept.pop();
    }
    kept.push(layout.end);

    let mut x = vec![layout.start];
    let mut cells = Vec::new();
    for pair in kept.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let medium = layout.medium_at((a + b) / 2.0);
        let wavelength = medium.mesh_speed() / mesh.max_frequency;
        let longest = wavelength / mesh.cells_per_wavelength;
        let count = (((b - a) / longest) - 1e-9).ceil().max(1.0) as usize;
        for n in 1..=count {
            x.push(if n == count {
                b
            } else {
                a + (b - a) * n as f64 / count as f64
            });
            cells.push(medium);
        }
    }
    (x, cells)
}

/// The PML's electric conductivity at a distance into it, S/m; the
/// magnetic conductivity follows from the matching condition σm/μ = σ/ε.
fn pml_profile(step: f64, medium: Medium) -> impl Fn(f64) -> f64 {
    let depth = PML_CELLS as f64 * step;
    let sigma_max = if medium.pec {
        0.0
    } else {
        -f64::from(PML_ORDER + 1) * PML_REFLECTION.ln() / (2.0 * medium.eta() * depth)
    };
    move |distance: f64| sigma_max * (distance / depth).min(1.0).powi(PML_ORDER)
}
