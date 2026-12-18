//! Conductors' walls where the geometry puts them
//! ([design](../../../book/src/design/fdtd-2d-conductors.md)).
//!
//! A wall cuts H cells in TM_y (H_y, whose contour is four E edges) and H
//! edges in TE_y (H_x and H_z, between two E_y nodes). A cut H takes its
//! update from the open part: in TM_y the open lengths of its edges over
//! the open area (Dey–Mittra), in TE_y the difference of E_y to the wall
//! over the distance to it. Areas and distances are floored where a
//! point's row of the update would pass Gershgorin's bound for the time
//! step, so the step stays. A lossy metal's wall adds its surface
//! impedance as a term in the cut H itself.

use super::{
    fields::Fields,
    grid::Line,
    medium::{MU_0, Materials},
    space::{Component, Lattice, Space, position, span},
};
use crate::data::material::lossy_metal;

/// Samples along an edge, and per axis over a cell, for open shares.
const SAMPLES: usize = 32;
/// How many times nodes beside walls are held, each round's walls
/// finding the next; the rest are floored.
const HOLD_ROUNDS: usize = 3;
/// How close to the stable limit a cut point's row may come.
const MARGIN: f64 = 0.95;
/// The lowest frequency a lossy metal's impedance is fitted from, as a
/// fraction of the highest.
const SURFACE_BAND: f64 = 1e-4;

/// One series term of a surface impedance R jω / (jω + p): a resistance
/// and an inductance in parallel, stepped by the trapezoidal rule.
#[derive(Debug, Clone, Copy)]
struct Term {
    /// R / (1 + p dt/2), Ω.
    resistance: f64,
    /// The inductor current's own share from one step to the next.
    alpha: f64,
    /// What the step's two H values add to it.
    beta: f64,
}

/// A lossy metal's wall at one H point.
#[derive(Debug, Clone)]
pub(super) struct Surface {
    /// The metal's material index.
    pub material: usize,
    /// How much wall the H stands for over its area, 1/m: the wall's
    /// length over the open area in TM_y, 1 over the distance to it in
    /// TE_y.
    weight: f64,
    /// The wall's length over the H point's full area, 1/m: what turns
    /// E_w into a loss density there.
    pub density: f64,
    terms: Vec<Term>,
}

/// An H point whose update is the conformal one.
#[derive(Debug, Clone)]
pub(super) struct Wall {
    pub component: Component,
    pub index: usize,
    /// The update's curl as Σ weight · E, 1/m.
    terms: Vec<(Component, usize, f64)>,
    /// What the curl is multiplied by, after the wall's resistance.
    b: f64,
    pub surface: Option<Surface>,
}

/// The walls' state from step to step.
#[derive(Debug, Clone, Default)]
pub(super) struct WallState {
    /// Each surface's H before the step.
    last: Vec<f64>,
    /// Each surface's inductor currents.
    currents: Vec<Vec<f64>>,
    /// Each surface's E on the wall over the last step.
    pub field: Vec<f64>,
    /// Each surface's H at the same time, the mean of the step's two.
    pub middle: Vec<f64>,
}

/// What a conductor's wall changes, per H point; the open shares of
/// conductors' E edges.
#[derive(Debug, Clone, Default)]
pub(super) struct Walls {
    pub list: Vec<Wall>,
    /// Indices into `list` of the walls with a surface, in order.
    surfaces: Vec<usize>,
}

impl Wall {
    /// The update's curl as Σ weight · E, 1/m.
    pub fn terms(&self) -> &[(Component, usize, f64)] {
        &self.terms
    }

    /// What the curl is multiplied by.
    pub fn factor(&self) -> f64 {
        self.b
    }
}

impl Walls {
    /// The walls of `space`'s conductors, its coefficients set for them:
    /// conformal with `conformal`, else on the staircase. Lossy metals'
    /// impedances are fitted up to `max_frequency` (Hz).
    pub fn new(
        space: &mut Space,
        materials: &Materials,
        conformal: bool,
        max_frequency: f64,
    ) -> Result<Self, String> {
        let geometry = Geometry {
            materials,
            conformal,
        };
        let mut list = Vec::new();
        list.extend(geometry.cells(space));
        let (edges, held) = geometry.edges(space);
        list.extend(edges);
        let ey = &mut space.seen[Component::Ey.index()];
        for (node, conductor) in held {
            ey.fixed[node] = true;
            ey.a[node] = 0.0;
            ey.b[node] = 0.0;
            ey.side[node] = u16::try_from(conductor).unwrap_or(super::space::NO_SIDE);
        }
        let dt = space.dt;
        for wall in &mut list {
            let seen = &mut space.seen[wall.component.index()];
            if space.sites[wall.component.index()]
                .iter()
                .any(|site| site.index == wall.index)
            {
                return Err(
                    "a conductor's wall cuts a point of a varying, dispersive or nonlinear \
                     material, whose update the wall's cannot join; keep such materials a cell \
                     away from conductors"
                        .into(),
                );
            }
            let (a, b) = (seen.a[wall.index], seen.b[wall.index]);
            // a = (1 − s)/(1 + s), b = (dt/μ)/(1 + s).
            let s = (1.0 - a) / (1.0 + a);
            let base = b * (1.0 + s);
            let mut g = 0.0;
            if let Some(surface) = &mut wall.surface {
                let (sigma, mu_r) = materials
                    .material(surface.material)
                    .metal
                    .expect("a lossy metal");
                surface.terms =
                    lossy_metal::fit(sigma, mu_r, SURFACE_BAND * max_frequency, max_frequency)
                        .into_iter()
                        .map(|branch| {
                            // The admittance's branch L, R = p L gives the
                            // impedance's term R' jω/(jω + p), R' = μ/(σ L).
                            let pole = branch.resistance / branch.inductance;
                            let resistance = mu_r * MU_0 / (sigma * branch.inductance);
                            let half = pole * dt / 2.0;
                            Term {
                                resistance: resistance / (1.0 + half),
                                alpha: (1.0 - half) / (1.0 + half),
                                beta: half / (1.0 + half),
                            }
                        })
                        .collect();
                let resistance: f64 = surface.terms.iter().map(|term| term.resistance).sum();
                g = base * surface.weight * resistance / 2.0;
            }
            // The main loop leaves a′H; the walls add the rest.
            seen.a[wall.index] = (1.0 - s - g) / (1.0 + s + g);
            seen.b[wall.index] = 0.0;
            wall.b = base / (1.0 + s + g);
        }
        let surfaces = (0..list.len())
            .filter(|&k| list[k].surface.is_some())
            .collect();
        Ok(Self { list, surfaces })
    }

    pub fn state(&self) -> WallState {
        WallState {
            last: vec![0.0; self.surfaces.len()],
            currents: self
                .surfaces
                .iter()
                .map(|&k| vec![0.0; self.list[k].surface.as_ref().map_or(0, |s| s.terms.len())])
                .collect(),
            field: vec![0.0; self.surfaces.len()],
            middle: vec![0.0; self.surfaces.len()],
        }
    }

    /// Keeps each surface's H before the step.
    pub fn keep(&self, state: &mut WallState, fields: &Fields) {
        for (last, &k) in state.last.iter_mut().zip(&self.surfaces) {
            let wall = &self.list[k];
            *last = fields
                .component(wall.component)
                .get(wall.index)
                .copied()
                .unwrap_or(0.0);
        }
    }

    /// Adds the walls' part of the H update, after the main loop left a′H.
    pub fn apply(&self, state: &mut WallState, fields: &mut Fields) {
        let mut surface = 0;
        for wall in &self.list {
            // A system the run does not step has no arrays.
            if fields.component(wall.component).is_empty() {
                surface += usize::from(wall.surface.is_some());
                continue;
            }
            let curl: f64 = wall
                .terms
                .iter()
                .map(|&(component, index, weight)| weight * fields.component(component)[index])
                .sum();
            let memory = match &wall.surface {
                Some(found) => {
                    let currents = &state.currents[surface];
                    let memory: f64 = found
                        .terms
                        .iter()
                        .zip(currents)
                        .map(|(term, current)| term.resistance * current)
                        .sum();
                    found.weight * memory
                }
                None => 0.0,
            };
            let value = &mut fields.component_mut(wall.component)[wall.index];
            *value += wall.b * (curl + memory);
            if let Some(found) = &wall.surface {
                let (before, after) = (state.last[surface], *value);
                let currents = &mut state.currents[surface];
                let mut field = 0.0;
                for (term, current) in found.terms.iter().zip(currents.iter_mut()) {
                    field += term.resistance * ((before + after) / 2.0 - *current);
                    *current = term.alpha * *current + term.beta * (before + after);
                }
                state.field[surface] = field;
                state.middle[surface] = (before + after) / 2.0;
                surface += 1;
            }
        }
    }

    /// The surfaces, in the order of [`WallState::field`].
    pub fn surfaces(&self) -> impl Iterator<Item = &Wall> {
        self.surfaces.iter().map(|&k| &self.list[k])
    }
}

/// Where conductors are, sampled.
struct Geometry<'a> {
    materials: &'a Materials,
    conformal: bool,
}

impl Geometry<'_> {
    /// The conductor at (x, z), if one.
    fn conductor(&self, x: f64, z: f64) -> Option<usize> {
        let material = self.materials.at(x, z);
        self.materials.material(material).pec.then_some(material)
    }

    /// The share of the segment from `from` to `to` outside conductors;
    /// on the staircase, whether its middle is.
    fn open(&self, from: (f64, f64), to: (f64, f64)) -> f64 {
        let count = if self.conformal { SAMPLES } else { 1 };
        let open = (0..count)
            .filter(|&k| {
                let t = (k as f64 + 0.5) / count as f64;
                let (x, z) = (from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1));
                self.conductor(x, z).is_none()
            })
            .count();
        open as f64 / count as f64
    }

    /// The share of a cell outside conductors, and the conductor most of
    /// the rest is; on the staircase, all of it open.
    fn area(&self, x: (f64, f64), z: (f64, f64)) -> (f64, Option<usize>) {
        let count = if self.conformal { SAMPLES } else { 3 };
        let mut open = 0;
        let mut found: Vec<(usize, usize)> = Vec::new();
        for j in 0..count {
            let zs = z.0 + (j as f64 + 0.5) / count as f64 * (z.1 - z.0);
            for i in 0..count {
                let xs = x.0 + (i as f64 + 0.5) / count as f64 * (x.1 - x.0);
                match self.conductor(xs, zs) {
                    None => open += 1,
                    Some(material) => match found.iter_mut().find(|(m, _)| *m == material) {
                        Some((_, n)) => *n += 1,
                        None => found.push((material, 1)),
                    },
                }
            }
        }
        let most = found.into_iter().max_by_key(|&(_, n)| n).map(|(m, _)| m);
        let share = if self.conformal {
            open as f64 / (count * count) as f64
        } else {
            1.0
        };
        (share, most)
    }

    /// A conductor on the segment from `from` to `to`, if one.
    fn along(&self, from: (f64, f64), to: (f64, f64)) -> Option<usize> {
        (0..SAMPLES).find_map(|k| {
            let t = (k as f64 + 0.5) / SAMPLES as f64;
            self.conductor(from.0 + t * (to.0 - from.0), from.1 + t * (to.1 - from.1))
        })
    }

    /// A lossy metal's surface for `material`, if it is one.
    fn surface(&self, material: Option<usize>, weight: f64, density: f64) -> Option<Surface> {
        let material = material?;
        self.materials.material(material).metal?;
        Some(Surface {
            material,
            weight,
            density,
            terms: Vec::new(),
        })
    }

    /// The H_y cells that conductors cut, inside the extent.
    fn cells(&self, space: &Space) -> Vec<Wall> {
        let (x, z) = (&space.x, &space.z);
        let (nx, nz) = (x.len(), z.len());
        let sx = space.layout.sx;
        let mut walls = Vec::new();
        for pz in span(Lattice::Cell, nz) {
            let (z0, z1) = (z.nodes[pz - 1], z.nodes[pz]);
            if inside_pml(z, (z0 + z1) / 2.0) {
                continue;
            }
            for px in span(Lattice::Cell, nx) {
                let (x0, x1) = (x.nodes[px - 1], x.nodes[px]);
                if inside_pml(x, (x0 + x1) / 2.0) || !self.materials.touched([x0, z0, x1, z1]) {
                    continue;
                }
                let (hx, hz) = (x1 - x0, z1 - z0);
                // Open shares of the four edges: Eₓ below and above, E_z
                // left and right.
                let bottom = self.open((x0, z0), (x1, z0));
                let top = self.open((x0, z1), (x1, z1));
                let left = self.open((x0, z0), (x0, z1));
                let right = self.open((x1, z0), (x1, z1));
                let shares = [bottom, top, left, right];
                if shares.iter().all(|&share| share == 1.0) || shares.iter().all(|&s| s == 0.0) {
                    continue;
                }
                let (area, inside) = self.area((x0, x1), (z0, z1));
                // A wall on a cell's edge leaves no conductor inside it.
                let conductor = inside.or_else(|| {
                    [
                        ((x0, z0), (x1, z0)),
                        ((x0, z1), (x1, z1)),
                        ((x0, z0), (x0, z1)),
                        ((x1, z0), (x1, z1)),
                    ]
                    .into_iter()
                    .zip(shares)
                    .filter(|&(_, share)| share < 1.0)
                    .find_map(|((from, to), _)| self.along(from, to))
                });
                let i = space.layout.at(px, pz);
                // The cell's row of the update, by Gershgorin's bound, may
                // not pass what keeps the step stable: a cell whose open
                // part is too small for its open edges counts as larger.
                // The edges' E lie in the medium outside, alike: a copy on a
                // periodic axis' last node, which is not stepped, counts as
                // the others.
                let b_h = space.seen(Component::Hy).b[i];
                let (ex, ez) = (space.seen(Component::Ex), space.seen(Component::Ez));
                let b_e = [ex.b[i], ex.b[i + sx], ez.b[i], ez.b[i + 1]];
                let largest = b_e.iter().copied().fold(0.0, f64::max);
                if largest == 0.0 {
                    continue;
                }
                let row = 2.0
                    * b_h
                    * largest
                    * (bottom * hx * space.izn[pz]
                        + top * hx * space.izn[pz + 1]
                        + left * hz * space.ixn[px]
                        + right * hz * space.ixn[px + 1]);
                let open = (area * hx * hz).max(row / (4.0 * MARGIN)).min(hx * hz);
                let terms = vec![
                    (Component::Ex, i, bottom * hx / open),
                    (Component::Ex, i + sx, -top * hx / open),
                    (Component::Ez, i, -left * hz / open),
                    (Component::Ez, i + 1, right * hz / open),
                ];
                // The wall closes the open part's boundary: its length is
                // what the edges' open lengths leave unbalanced.
                let length = ((right - left) * hz).hypot((top - bottom) * hx);
                walls.push(Wall {
                    component: Component::Hy,
                    index: i,
                    terms,
                    b: 0.0,
                    surface: self.surface(conductor, length / open, length / (hx * hz)),
                });
            }
        }
        walls
    }

    /// The H_x (along z) and H_z (along x) edges between an E_y node in a
    /// conductor and one outside, inside the extent, and the E_y nodes
    /// held at 0 beside a wall, with their conductors.
    ///
    /// Where a wall passes so near an E_y node that the cut edge's distance
    /// would be floored for the time step, the floor would move the wall by
    /// up to half a cell. The node is held at 0 instead, as if the wall ran
    /// through it, and the edges into it from outside reach to the true
    /// wall beyond it: longer than a cell, they need no floor.
    fn edges(&self, space: &Space) -> (Vec<Wall>, Vec<(usize, usize)>) {
        let mut held: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
        let ey = space.seen(Component::Ey);
        let general: std::collections::HashSet<usize> = space.sites[Component::Ey.index()]
            .iter()
            .map(|site| site.index)
            .collect();
        let mut round = 0;
        loop {
            let (cut, floors) = self.cut_edges(space, &held);
            round += 1;
            let mut more = false;
            if self.conformal && round <= HOLD_ROUNDS {
                for (k, &(_, _, node, conductor, distance, length, _)) in cut.iter().enumerate() {
                    if distance < floors[k]
                        && distance < 0.5 * length
                        && !general.contains(&node)
                        && ey.b.get(node).is_some_and(|&b| b > 0.0)
                        && !held.contains_key(&node)
                    {
                        held.insert(node, conductor);
                        more = true;
                    }
                }
            }
            if !more {
                let walls = self.edge_walls(cut, floors);
                let mut held: Vec<(usize, usize)> = held.into_iter().collect();
                held.sort_unstable();
                return (walls, held);
            }
        }
    }

    /// The cut edges with `held` nodes counted inside their conductors:
    /// (component, index, outer node, conductor, distance, length, sign of
    /// the outer node's weight), and each one's floor.
    #[allow(clippy::type_complexity)]
    fn cut_edges(
        &self,
        space: &Space,
        held: &std::collections::HashMap<usize, usize>,
    ) -> (
        Vec<(Component, usize, usize, usize, f64, f64, f64)>,
        Vec<f64>,
    ) {
        let (x, z) = (&space.x, &space.z);
        let (nx, nz) = (x.len(), z.len());
        let sx = space.layout.sx;
        let mut cut = Vec::new();
        for component in [Component::Hx, Component::Hz] {
            let (lx, lz) = component.lattice();
            for pz in span(lz, nz) {
                for px in span(lx, nx) {
                    let (xc, zc) = (position(x, lx, px), position(z, lz, pz));
                    if inside_pml(x, xc) || inside_pml(z, zc) {
                        continue;
                    }
                    let i = space.layout.at(px, pz);
                    // The edge's E_y nodes, low and high, and its length.
                    let (low, high, step, length) = match component {
                        Component::Hx => {
                            ((xc, z.nodes[pz - 1]), (xc, z.nodes[pz]), sx, z.h[pz - 1])
                        }
                        _ => ((x.nodes[px - 1], zc), (x.nodes[px], zc), 1, x.h[px - 1]),
                    };
                    let inside = |at: (f64, f64), index: usize| {
                        self.conductor(at.0, at.1)
                            .or_else(|| held.get(&index).copied())
                    };
                    let (in_low, in_high) = (inside(low, i), inside(high, i + step));
                    let (outer, inner, conductor, sign, node) = match (in_low, in_high) {
                        (None, Some(found)) => (low, high, found, 1.0, i),
                        (Some(found), None) => (high, low, found, -1.0, i + step),
                        _ => continue,
                    };
                    let distance = if !self.conformal {
                        length
                    } else if self.conductor(inner.0, inner.1).is_some() {
                        self.crossing(outer, inner) * length
                    } else {
                        // A held node: the wall lies beyond it, if within
                        // another edge, else on it.
                        let beyond = (2.0 * inner.0 - outer.0, 2.0 * inner.1 - outer.1);
                        match self.conductor(beyond.0, beyond.1) {
                            Some(_) => self.crossing(outer, beyond) * 2.0 * length,
                            None => length,
                        }
                    };
                    // Hₓ steps by +(∂E_y/∂z), H_z by −(∂E_y/∂x): the wall's
                    // E is 0, so only the outer node is left.
                    let orientation = if component == Component::Hx {
                        1.0
                    } else {
                        -1.0
                    };
                    cut.push((
                        component,
                        i,
                        node,
                        conductor,
                        distance,
                        length,
                        -orientation * sign,
                    ));
                }
            }
        }
        // Each outer node's row of the update, by Gershgorin's bound, may
        // not pass what keeps the step stable: the edges it shares with
        // walls split what its uncut edges leave.
        let ey = space.seen(Component::Ey);
        let mut floors = vec![0.0; cut.len()];
        let mut done = vec![false; cut.len()];
        for k in 0..cut.len() {
            if done[k] {
                continue;
            }
            let node = cut[k].2;
            let mine: Vec<usize> = (k..cut.len()).filter(|&m| cut[m].2 == node).collect();
            let (px, pz) = (node % sx, node / sx);
            let b_e = ey.b[node];
            let mut uncut = 0.0;
            // The node's four H edges: (component, index, other node,
            // length, 1 / its dual length).
            let edges = [
                (
                    Component::Hx,
                    node.wrapping_sub(sx),
                    node.wrapping_sub(sx),
                    pz.checked_sub(2).map(|c| z.h[c]),
                    space.izn[pz],
                ),
                (
                    Component::Hx,
                    node,
                    node + sx,
                    z.h.get(pz - 1).copied(),
                    space.izn[pz],
                ),
                (
                    Component::Hz,
                    node.wrapping_sub(1),
                    node.wrapping_sub(1),
                    px.checked_sub(2).map(|c| x.h[c]),
                    space.ixn[px],
                ),
                (
                    Component::Hz,
                    node,
                    node + 1,
                    x.h.get(px - 1).copied(),
                    space.ixn[px],
                ),
            ];
            let mut shares = Vec::new();
            for (component, index, other, length, inverse) in edges {
                let Some(length) = length else { continue };
                let b_h = space.seen(component).b.get(index).copied().unwrap_or(0.0);
                let term = b_e * inverse * b_h / length;
                match mine
                    .iter()
                    .find(|&&m| cut[m].0 == component && cut[m].1 == index)
                {
                    Some(&m) => shares.push((m, b_e * inverse * b_h)),
                    None => {
                        let open =
                            ey.b.get(other).is_some_and(|&b| b > 0.0) && !held.contains_key(&other);
                        uncut += term * if open { 2.0 } else { 1.0 };
                    }
                }
            }
            let budget = (4.0 * MARGIN - uncut) / shares.len().max(1) as f64;
            for (m, factor) in shares {
                // factor / d ≤ budget.
                floors[m] = if budget > 0.0 {
                    factor / budget
                } else {
                    f64::INFINITY
                };
            }
            for m in mine {
                done[m] = true;
            }
        }
        (cut, floors)
    }

    fn edge_walls(
        &self,
        cut: Vec<(Component, usize, usize, usize, f64, f64, f64)>,
        floors: Vec<f64>,
    ) -> Vec<Wall> {
        cut.into_iter()
            .zip(floors)
            .map(
                |((component, index, node, conductor, distance, length, weight), floor)| {
                    let distance = distance.max(floor).min(2.0 * length);
                    Wall {
                        component,
                        index,
                        terms: vec![(Component::Ey, node, weight / distance)],
                        b: 0.0,
                        surface: self.surface(Some(conductor), 1.0 / distance, 1.0 / length),
                    }
                },
            )
            .collect()
    }

    /// Where the segment from `outer`, outside conductors, to `inner`,
    /// inside, first meets one, as a share of its length.
    fn crossing(&self, outer: (f64, f64), inner: (f64, f64)) -> f64 {
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let middle = (low + high) / 2.0;
            let at = (
                outer.0 + middle * (inner.0 - outer.0),
                outer.1 + middle * (inner.1 - outer.1),
            );
            if self.conductor(at.0, at.1).is_some() {
                high = middle;
            } else {
                low = middle;
            }
        }
        (low + high) / 2.0
    }
}

/// Whether `position` lies in the PML of `line`, where conductors stay on
/// the staircase.
fn inside_pml(line: &Line, position: f64) -> bool {
    line.pml_depth(position) > 0.0
}
