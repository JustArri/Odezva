//! Conductors' walls where the geometry puts them
//! ([design](../../../book/src/design/fdtd-3d.md)).
//!
//! Every H component lies at the middle of a cell face whose contour is
//! four E edges. A conductor that cuts a face leaves an open part, of
//! area A, and the face's H takes its update from it (Dey–Mittra):
//! μ A ∂H/∂t = −Σ ±ℓ E, with ℓ each edge's length outside the conductors.
//! Areas are floored where the face's row of the update would pass the
//! uncut row's by more than the time step leaves, so the step stays. A
//! lossy metal's wall adds its surface impedance as a term in the cut H.
//!
//! Each edge takes one length in every face it bounds, so in e = (ℓ/Δ) E
//! the update is Yee's with ε Δ/ℓ on the edge and μ A/(ΔΔ) on the face,
//! and keeps its energy; ports solve their modes in these media.

use super::{
    fields::Fields,
    medium::{MU_0, Materials},
    space::{Component, Entry, Lattice, Space, key, position, span},
};
use crate::data::material::lossy_metal;
use odezva_fdtd::grid::End;
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};

/// Samples along an edge, and per axis over a face, for open shares.
const SAMPLES: usize = 32;
/// Samples per axis over the cube a wall's normal is found in.
const NORMAL_SAMPLES: usize = 6;
/// The most a lossy wall's length grows by for its tilt to its face.
const TILT_LIMIT: f64 = 2.0;
/// How close to the stable limit a cut face's row may come.
pub(super) const MARGIN: f64 = 0.95;
/// The lowest frequency a lossy metal's impedance is fitted from, as a
/// fraction of the highest.
pub(super) const SURFACE_BAND: f64 = 1e-4;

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
    /// The wall's length over the face's open area, 1/m.
    weight: f64,
    /// The wall's length across the face, m.
    pub length: f64,
    terms: Vec<Term>,
}

impl Surface {
    /// Its weight, 1/m, and each term's resistance, Ω, and the share its
    /// inductor current keeps and takes of the step's two H values, as a
    /// GPU steps them.
    pub fn terms(&self) -> (f64, Vec<[f64; 3]>) {
        (
            self.weight,
            self.terms
                .iter()
                .map(|term| [term.resistance, term.alpha, term.beta])
                .collect(),
        )
    }
}

/// An H point whose update is the conformal one.
#[derive(Debug, Clone)]
pub(super) struct Wall {
    pub component: Component,
    pub index: usize,
    /// The update's curl as Σ weight · E, 1/m, E by component and index.
    pub terms: Vec<(Component, usize, f64)>,
    /// What the curl is multiplied by, after the wall's resistance.
    pub b: f64,
    /// The face's open share, as the update counts it: with what it
    /// borrows.
    pub open: f64,
    /// The neighbors it borrows area from.
    pub borrowed: Vec<Borrow>,
    pub surface: Option<Surface>,
}

/// A neighbor a face borrows area from, by axis and step (±1): the share
/// β of the neighbor's open area it takes, and that share of the
/// neighbor's circulation over its own area, the curl's weight on it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Borrow {
    pub axis: usize,
    pub step: isize,
    pub beta: f64,
    pub share: f64,
}

/// An E point's part of the update from the faces' borrowing: E takes
/// b Σ weight · H, H by component and index, with b its medium's.
#[derive(Debug, Clone)]
pub(super) struct Lent {
    pub component: Component,
    pub index: usize,
    pub terms: Vec<(Component, usize, f64)>,
}

/// The most of its open area a face lends to faces beside it.
const MOST_LENT: f64 = 0.5;

/// The walls' state from step to step.
#[derive(Debug, Clone, Default)]
pub(super) struct WallState {
    /// Each surface's H before the step.
    last: Vec<f64>,
    /// Each surface's inductor currents.
    currents: Vec<Vec<f64>>,
    /// Each surface's H at the step's middle, the mean of H before and
    /// after it, and the tangential E on the wall it met, for the energy
    /// balance.
    pub middle: Vec<f64>,
    pub field: Vec<f64>,
}

/// The H points conductors' walls cut.
#[derive(Debug, Clone, Default)]
pub(super) struct Walls {
    pub list: Vec<Wall>,
    /// The E points whose update the faces' borrowing adds to.
    pub electric: Vec<Lent>,
    /// Indices into `list` of the walls with a surface, in order.
    surfaces: Vec<usize>,
    /// Each wall's index in `list`, by its H's place in the fields.
    places: HashMap<usize, usize>,
    /// The open share of each E edge a conductor cuts, by its place, as
    /// the update steps it.
    shares: HashMap<usize, f64>,
    /// The open share of each E edge on the PML's face that the update
    /// steps whole, by its place.
    cut_shares: HashMap<usize, f64>,
    /// The E edges thin wires hold at 0, by their place, with their
    /// table places before: an element's device on one takes it back.
    wire_edges: HashMap<usize, u32>,
    size: usize,
}

impl Walls {
    /// The places (component · size + index) whose update a wall, a cut
    /// share, a borrowing or a thin wire changes.
    pub fn changed(&self) -> HashSet<usize> {
        self.places
            .keys()
            .chain(self.shares.keys())
            .chain(self.cut_shares.keys())
            .chain(self.wire_edges.keys())
            .copied()
            .chain(
                self.electric
                    .iter()
                    .map(|lent| lent.component.index() * self.size + lent.index),
            )
            .collect()
    }

    /// The walls of `space`'s conductors, its coefficients set for them;
    /// none on the staircase (`conformal` false). Lossy metals'
    /// impedances are fitted up to `max_frequency` (Hz); `courant` is the
    /// share of the stable step the run takes.
    pub fn new(
        space: &mut Space,
        materials: &Materials,
        conformal: bool,
        courant: f64,
        max_frequency: f64,
        joints: &[[f64; 3]],
    ) -> Result<Self, String> {
        let geometry = Geometry::new(materials);
        // On the staircase a lossy metal's faces still carry its
        // impedance, at their whole area.
        let (mut list, shares, cut_shares, lent) = if conformal {
            geometry.faces(space, MARGIN / (courant * courant))
        } else {
            (
                geometry.staircase(space),
                HashMap::new(),
                HashMap::new(),
                Vec::new(),
            )
        };
        let wires = geometry.wires(space, joints)?;
        let size = space.layout.size();
        let mut walls_at: HashMap<usize, usize> = list
            .iter()
            .enumerate()
            .map(|(k, wall)| (wall.component.index() * size + wall.index, k))
            .collect();
        // A thin wire's first ring of cells takes the wire's capacitance
        // and inductance (Railton, Paul, Craddock and Hilton, 2005): ε w
        // on the E edges at its nodes, μ/w on every face those edges
        // bound, each face with the least w of its edges. So that no wave
        // runs out from the wire faster than light (Taniguchi, Baba,
        // Nagaoka and Ametani, 2008): past w = 1 the faces across the
        // wire's axis keep μ and the edges along the wire one cell off
        // take ε w too, below 1 those faces take μ/w as the rest. Only
        // materials change, so the update keeps its energy and its charge
        // at any bend and on any grid, at the grid's own time step.
        let held: HashSet<usize> = wires.edges.iter().copied().collect();
        let mut edges: HashMap<usize, (Component, [usize; 3], f64, Option<usize>)> = HashMap::new();
        for &(component, p, weight, axis) in &wires.across {
            let index = space.layout.at(p);
            let place = component.index() * size + index;
            if held.contains(&place) || space.entry(component, index).b == 0.0 {
                continue;
            }
            let found = edges.entry(place).or_insert((component, p, weight, axis));
            found.2 = found.2.min(weight);
        }
        let mut outer: HashMap<usize, (Component, [usize; 3], f64)> = HashMap::new();
        for &(component, p, weight) in &wires.outer {
            let index = space.layout.at(p);
            let place = component.index() * size + index;
            if held.contains(&place)
                || edges.contains_key(&place)
                || space.entry(component, index).b == 0.0
            {
                continue;
            }
            let found = outer.entry(place).or_insert((component, p, weight));
            found.2 = found.2.max(weight);
        }
        // A free end's node sits mid-way in its dual cell, whose half past
        // the end would hold the wire's charge as though it went on: its E
        // edges across the wire take half their weight. Their faces take it
        // too, as any weight; ε alone halved left them stiffer than the
        // time step allows, and an end's cell grew without bound.
        for (beyond, across) in &wires.ends {
            if held.contains(beyond) || space.places[*beyond] == 0 {
                continue;
            }
            for &(component, index) in across {
                if let Some(edge) = edges.get_mut(&(component.index() * size + index)) {
                    edge.2 /= 2.0;
                }
            }
        }
        let mut faces: HashMap<usize, (Component, [usize; 3], f64)> = HashMap::new();
        for &(component, p, weight, axis) in edges.values() {
            let e = component.axis();
            for u in (0..3).filter(|&u| u != e) {
                // Across the wire's axis, μ/w only below one.
                let weight = if axis == Some(u) {
                    weight.min(1.0)
                } else {
                    weight
                };
                let v = 3 - e - u;
                for qv in [p[v] - 1, p[v]] {
                    if qv < 1 || qv >= space.lines[v].len() {
                        continue;
                    }
                    let mut q = p;
                    q[v] = qv;
                    let h = Component::along(false, u);
                    let found = faces
                        .entry(h.index() * size + space.layout.at(q))
                        .or_insert((h, q, weight));
                    found.2 = found.2.min(weight);
                }
            }
        }
        for &(component, p, weight) in edges
            .values()
            .map(|&(component, p, weight, _)| (component, p, weight))
            .chain(outer.into_values())
            .collect::<Vec<_>>()
            .iter()
        {
            let index = space.layout.at(p);
            let entry = *space.entry(component, index);
            space.set_entry(component, index, entry.value * weight, entry.sigma * weight);
        }
        for (place, (component, q, weight)) in faces {
            match walls_at.get(&place) {
                Some(&k) => {
                    for term in &mut list[k].terms {
                        term.2 *= weight;
                    }
                }
                None => {
                    let Some((_, edges, _)) = geometry.face_at(space, component, q) else {
                        continue;
                    };
                    walls_at.insert(place, list.len());
                    list.push(Wall {
                        component,
                        index: space.layout.at(q),
                        terms: edges
                            .iter()
                            .map(|edge| (edge.component, edge.index, edge.weight * weight))
                            .collect(),
                        b: 0.0,
                        open: 1.0,
                        borrowed: Vec::new(),
                        surface: None,
                    });
                }
            }
        }
        let dt = space.dt;
        let size = space.layout.size();
        let sites: HashSet<usize> = space
            .sites
            .iter()
            .enumerate()
            .flat_map(|(c, sites)| sites.iter().map(move |site| c * size + site.index))
            .collect();
        // Each entry's last place in the table.
        let mut places: HashMap<[u64; 4], u32> = space
            .table
            .iter()
            .enumerate()
            .map(|(place, entry)| (key(entry), place as u32))
            .collect();
        for wall in &mut list {
            let at = wall.component.index() * size + wall.index;
            if sites.contains(&at) {
                return Err(
                    "a conductor's wall cuts a point of a magnetically dispersive or varying \
                     material, whose update the wall's cannot join; keep such materials a cell \
                     away from conductors"
                        .into(),
                );
            }
            let entry = space.table[space.places[at] as usize];
            // a = (1 − s)/(1 + s), b = (dt/μ)/(1 + s).
            let s = (1.0 - entry.a) / (1.0 + entry.a);
            let base = entry.b * (1.0 + s);
            let mut g = 0.0;
            if let Some(surface) = &mut wall.surface {
                let (sigma, mu_r) = materials.axes[0].list[surface.material]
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
            let entry = Entry {
                a: (1.0 - s - g) / (1.0 + s + g),
                b: 0.0,
                value: entry.value,
                sigma: entry.sigma,
            };
            let table = &mut space.table;
            space.places[at] = *places.entry(key(&entry)).or_insert_with(|| {
                table.push(entry);
                (table.len() - 1) as u32
            });
            wall.b = base / (1.0 + s + g);
        }
        let surfaces = (0..list.len())
            .filter(|&k| list[k].surface.is_some())
            .collect();
        let places = list
            .iter()
            .enumerate()
            .map(|(k, wall)| (wall.component.index() * size + wall.index, k))
            .collect();
        let mut held = HashMap::new();
        for place in wires.edges {
            held.insert(place, space.places[place]);
            space.places[place] = 0;
        }
        // The lenders' E edges: b (H_s − H_n) weighted, merged per edge.
        let mut electric: Vec<Lent> = Vec::new();
        let mut electric_at: HashMap<usize, usize> = HashMap::new();
        for (component, index, h, borrower, lender, weight) in lent {
            let at = component.index() * size + index;
            let k = *electric_at.entry(at).or_insert_with(|| {
                electric.push(Lent {
                    component,
                    index,
                    terms: Vec::new(),
                });
                electric.len() - 1
            });
            for (place, value) in [(borrower, weight), (lender, -weight)] {
                let terms = &mut electric[k].terms;
                match terms.iter_mut().find(|term| term.0 == h && term.1 == place) {
                    Some(term) => term.2 += value,
                    None => terms.push((h, place, value)),
                }
            }
        }
        Ok(Self {
            list,
            electric,
            surfaces,
            places,
            shares,
            cut_shares,
            wire_edges: held,
            size,
        })
    }

    /// The table place a thin wire held the E edge at `place` from, so an
    /// element's device can take the edge back.
    pub fn wire_edge(&self, place: usize) -> Option<u32> {
        self.wire_edges.get(&place).copied()
    }

    /// The wall at an H point, if one.
    pub fn at(&self, component: Component, index: usize) -> Option<&Wall> {
        let k = self.places.get(&(component.index() * self.size + index))?;
        Some(&self.list[*k])
    }

    /// The open share of an E edge.
    pub fn share(&self, component: Component, index: usize) -> f64 {
        let place = component.index() * self.size + index;
        self.shares.get(&place).copied().unwrap_or(1.0)
    }

    /// The open share of an E edge as the conductors cut it, which on the
    /// PML's face its medium carries: ε over it.
    pub fn cut_share(&self, component: Component, index: usize) -> f64 {
        let place = component.index() * self.size + index;
        self.cut_shares
            .get(&place)
            .copied()
            .unwrap_or_else(|| self.share(component, index))
    }

    /// Whether the walls close the E edge at `index` whole.
    pub fn closed(&self, component: Component, index: usize) -> bool {
        self.share(component, index) == 0.0
    }

    /// The open share of an H face, as its update counts it.
    pub fn open(&self, component: Component, index: usize) -> f64 {
        self.at(component, index).map_or(1.0, |wall| wall.open)
    }

    /// The neighbors a wall at an H point borrows area from (see
    /// [`Wall::borrowed`]).
    pub fn borrowed(&self, component: Component, index: usize) -> &[Borrow] {
        self.at(component, index).map_or(&[], |wall| &wall.borrowed)
    }

    /// The walls with a surface, in the order of their state.
    pub fn surfaces(&self) -> impl Iterator<Item = &Wall> {
        self.surfaces.iter().map(|&k| &self.list[k])
    }

    pub fn state(&self) -> WallState {
        WallState {
            last: vec![0.0; self.surfaces.len()],
            middle: vec![0.0; self.surfaces.len()],
            field: vec![0.0; self.surfaces.len()],
            currents: self
                .surfaces
                .iter()
                .map(|&k| vec![0.0; self.list[k].surface.as_ref().map_or(0, |s| s.terms.len())])
                .collect(),
        }
    }

    /// Keeps each surface's H before the step.
    pub fn keep(&self, state: &mut WallState, fields: &Fields) {
        for (last, &k) in state.last.iter_mut().zip(&self.surfaces) {
            let wall = &self.list[k];
            *last = fields.at(wall.component, wall.index);
        }
    }

    /// Adds the borrowing faces' part of the E update, after the main loop.
    /// Each E steps with its medium as the run has it: a point that some
    /// later stage holds at 0 takes none.
    pub fn apply_e(&self, space: &Space, fields: &mut Fields) {
        for lent in &self.electric {
            let b = space.entry(lent.component, lent.index).b;
            if b == 0.0 {
                continue;
            }
            let curl: f64 = lent
                .terms
                .iter()
                .map(|&(component, index, weight)| weight * fields.at(component, index))
                .sum();
            fields.add_at(lent.component, lent.index, b * curl);
        }
    }

    /// Adds the walls' part of the H update, after the main loop left a′H.
    pub fn apply(&self, state: &mut WallState, fields: &mut Fields) {
        let mut surface = 0;
        for wall in &self.list {
            let curl: f64 = wall
                .terms
                .iter()
                .map(|&(component, index, weight)| weight * fields.at(component, index))
                .sum();
            let memory = match &wall.surface {
                Some(found) => {
                    let memory: f64 = found
                        .terms
                        .iter()
                        .zip(&state.currents[surface])
                        .map(|(term, current)| term.resistance * current)
                        .sum();
                    found.weight * memory
                }
                None => 0.0,
            };
            fields.add_at(wall.component, wall.index, wall.b * (curl + memory));
            if let Some(found) = &wall.surface {
                let (before, after) = (state.last[surface], fields.at(wall.component, wall.index));
                // The update took the wall's E as R (before + after)/2 less
                // the memory, which the currents still held from before.
                let resistance: f64 = found.terms.iter().map(|term| term.resistance).sum();
                state.middle[surface] = (before + after) / 2.0;
                state.field[surface] = resistance * state.middle[surface] - memory / found.weight;
                for (term, current) in found.terms.iter().zip(&mut state.currents[surface]) {
                    *current = term.alpha * *current + term.beta * (before + after);
                }
                surface += 1;
            }
        }
    }
}

/// Thin wires on the grid.
#[derive(Default)]
struct WireGrid {
    /// The places of the E edges along them, held at 0.
    edges: Vec<usize>,
    /// The E edges at their nodes off the wire, across it and past its
    /// free ends: component, p, the weight w ([`wire_weight`]) and, for
    /// one across it, the wire's axis.
    across: Vec<(Component, [usize; 3], f64, Option<usize>)>,
    /// The E edges along a wire one cell off it, at the far nodes of
    /// those across it whose weight is past one: component, p and w.
    outer: Vec<(Component, [usize; 3], f64)>,
    /// Each free end of a wire's path: the place of the E edge past it
    /// along the wire, and the E edges across the wire at the end's node.
    ends: Vec<(usize, Vec<(Component, usize)>)>,
}

/// Where conductors are, sampled.
struct Geometry<'a> {
    materials: &'a Materials,
    /// The boxes outside which no point is in a conductor, (x0, y0, z0,
    /// x1, y1, z1): the conductors', or every object's in a conducting
    /// background.
    boxes: Vec<[f64; 6]>,
}

/// A face of an H component: its axes (u, v, w), u its normal, and its
/// spans.
#[derive(Debug, Clone)]
struct Face {
    u: usize,
    v: usize,
    w: usize,
    at: f64,
    v_span: (f64, f64),
    w_span: (f64, f64),
}

impl Face {
    fn point(&self, v: f64, w: f64) -> [f64; 3] {
        let mut point = [0.0; 3];
        point[self.u] = self.at;
        point[self.v] = v;
        point[self.w] = w;
        point
    }
}

impl<'a> Geometry<'a> {
    fn new(materials: &'a Materials) -> Self {
        let pec = |material: usize| materials.values[material][0].pec;
        let boxes = materials
            .objects
            .iter()
            .filter(|&&(_, _, material)| pec(materials.background) || pec(material))
            .map(|&(_, bounds, _)| bounds)
            .collect();
        Self { materials, boxes }
    }

    /// The conductor at `point`, if one.
    fn conductor(&self, point: [f64; 3]) -> Option<usize> {
        let material = self.materials.at(point);
        self.materials.values[material][0].pec.then_some(material)
    }

    /// The share of the segment from `from` to `to` outside conductors.
    fn open(&self, from: [f64; 3], to: [f64; 3]) -> f64 {
        let open = (0..SAMPLES)
            .filter(|&k| {
                let t = (k as f64 + 0.5) / SAMPLES as f64;
                self.conductor(std::array::from_fn(|a| from[a] + t * (to[a] - from[a])))
                    .is_none()
            })
            .count();
        open as f64 / SAMPLES as f64
    }

    /// The share of a face outside conductors, and the conductor most of
    /// the rest is.
    fn area(&self, face: &Face) -> (f64, Option<usize>) {
        let mut open = 0;
        let mut found: Vec<(usize, usize)> = Vec::new();
        let (v, w) = (face.v_span, face.w_span);
        for j in 0..SAMPLES {
            let ws = w.0 + (j as f64 + 0.5) / SAMPLES as f64 * (w.1 - w.0);
            for i in 0..SAMPLES {
                let vs = v.0 + (i as f64 + 0.5) / SAMPLES as f64 * (v.1 - v.0);
                match self.conductor(face.point(vs, ws)) {
                    None => open += 1,
                    Some(material) => match found.iter_mut().find(|(m, _)| *m == material) {
                        Some((_, n)) => *n += 1,
                        None => found.push((material, 1)),
                    },
                }
            }
        }
        let most = found.into_iter().max_by_key(|&(_, n)| n).map(|(m, _)| m);
        (open as f64 / (SAMPLES * SAMPLES) as f64, most)
    }

    /// The share of its wall a face's H stands for, past the wall's length
    /// across the face: 1/√(1 − n_u²) for the wall's normal n, found from
    /// where the conductor lies in a cube about the face. Per unit area a
    /// wall tilted to the face crosses faces of its axis √(1 − n_u²) as
    /// often as one square to them, and H along u is tangential to it all
    /// the same, so each component takes the whole of the wall.
    fn tilt(&self, face: &Face) -> f64 {
        let (v, w) = (face.v_span, face.w_span);
        let side = (v.1 - v.0).min(w.1 - w.0);
        let center = face.point((v.0 + v.1) / 2.0, (w.0 + w.1) / 2.0);
        let mut moment = [0.0; 3];
        let n = NORMAL_SAMPLES;
        for k in 0..n * n * n {
            let offset: [f64; 3] = std::array::from_fn(|a| {
                let i = k / n.pow(a as u32) % n;
                ((i as f64 + 0.5) / n as f64 - 0.5) * side
            });
            let point = std::array::from_fn(|a| center[a] + offset[a]);
            if self.conductor(point).is_some() {
                for a in 0..3 {
                    moment[a] += offset[a];
                }
            }
        }
        let norm = moment.iter().map(|m| m * m).sum::<f64>().sqrt();
        if norm == 0.0 {
            return 1.0;
        }
        let across = moment[face.u] / norm;
        (1.0 / (1.0 - across * across).max(0.0).sqrt()).min(TILT_LIMIT)
    }

    /// A conductor on the segment from `from` to `to`, if one.
    fn along(&self, from: [f64; 3], to: [f64; 3]) -> Option<usize> {
        (0..SAMPLES).find_map(|k| {
            let t = (k as f64 + 0.5) / SAMPLES as f64;
            self.conductor(std::array::from_fn(|a| from[a] + t * (to[a] - from[a])))
        })
    }

    /// A conductor on the segment from `from` to `to` or on one a hair
    /// beside it: on a conductor's face another object owns, the face's.
    fn beside(&self, from: [f64; 3], to: [f64; 3]) -> Option<usize> {
        self.along(from, to).or_else(|| {
            let axis = (0..3)
                .max_by(|&a, &b| (to[a] - from[a]).abs().total_cmp(&(to[b] - from[b]).abs()))
                .expect("three axes");
            let small = 1e-6 * (to[axis] - from[axis]).abs();
            let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
            [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
                .into_iter()
                .find_map(|(ob, oc): (f64, f64)| {
                    let shift = |mut point: [f64; 3]| {
                        point[b] += ob * small;
                        point[c] += oc * small;
                        point
                    };
                    self.along(shift(from), shift(to))
                })
        })
    }

    /// The thin wires on the grid: the E edges along them, by their places,
    /// and the other E edges at their nodes, each with its weight w
    /// ([`wire_weight`]): the first ring of cells holds 1/w times the
    /// inductance and w times the capacitance the grid gives a bare line
    /// of edges, so that the wire carries those of its radius; a free
    /// end's edge past it takes the end's least weight. The wire's own edges are held; an element's device on one
    /// keeps its E.
    ///
    /// A wire's end is free unless a device ends at it (`joints`) or
    /// another wire's run passes through it.
    fn wires(&self, space: &Space, joints: &[[f64; 3]]) -> Result<WireGrid, String> {
        let size = space.layout.size();
        let mut grid = WireGrid::default();
        for super::medium::Wire {
            name, radius, runs, ..
        } in &self.materials.wires
        {
            let node = |axis: usize, value: f64| -> Result<usize, String> {
                let line = &space.lines[axis];
                let k = (line.first..=line.last)
                    .min_by(|&a, &b| {
                        (line.nodes[a] - value)
                            .abs()
                            .total_cmp(&(line.nodes[b] - value).abs())
                    })
                    .ok_or("the grid has no nodes")?;
                let cell = line.h[k.min(line.h.len() - 1)];
                if (line.nodes[k] - value).abs() > 1e-6 * cell {
                    return Err(format!("wire '{name}' runs off the mesh lines"));
                }
                Ok(k)
            };
            let ends = [
                runs.first()
                    .map(|&(a, from, to)| (a, from, from[a] > to[a])),
                runs.last().map(|&(a, from, to)| (a, to, to[a] > from[a])),
            ];
            let on_run = |&(axis, from, to): &(usize, [f64; 3], [f64; 3]), at: [f64; 3]| {
                let (lo, hi) = (from[axis].min(to[axis]), from[axis].max(to[axis]));
                (0..3).all(|b| {
                    let tolerance = 1e-9 * (1.0 + at[b].abs());
                    if b == axis {
                        at[b] >= lo - tolerance && at[b] <= hi + tolerance
                    } else {
                        (at[b] - from[b]).abs() <= tolerance
                    }
                })
            };
            for (a, at, upward) in ends.into_iter().flatten() {
                let close = |point: &[f64; 3]| {
                    (0..3).all(|b| (point[b] - at[b]).abs() <= 1e-9 * (1.0 + at[b].abs()))
                };
                let joined = joints.iter().any(close)
                    || self.materials.wires.iter().any(|other| {
                        !std::ptr::eq(&other.runs, runs)
                            && other.runs.iter().any(|run| on_run(run, at))
                    });
                if joined {
                    continue;
                }
                let mut p = [0; 3];
                for axis in 0..3 {
                    p[axis] = node(axis, at[axis])? + 1;
                }
                // An E edge's p is its upper node's, plus one on its axis.
                let mut beyond = p;
                if !upward {
                    beyond[a] -= 1;
                }
                if beyond[a] < 1 || beyond[a] >= space.lines[a].len() {
                    continue;
                }
                let place = Component::along(true, a).index() * size + space.layout.at(beyond);
                let mut across = Vec::new();
                let mut weight = f64::INFINITY;
                for b in [(a + 1) % 3, (a + 2) % 3] {
                    for qb in [p[b] - 1, p[b]] {
                        if qb < 1 || qb >= space.lines[b].len() {
                            continue;
                        }
                        let mut q = p;
                        q[b] = qb;
                        across.push((Component::along(true, b), space.layout.at(q)));
                        if let Some(w) = wire_weight(space.lines[b].h[qb - 1], *radius) {
                            weight = weight.min(w);
                        }
                    }
                }
                // The edge past the end holds the end's own charge.
                if weight.is_finite() {
                    grid.across
                        .push((Component::along(true, a), beyond, weight, None));
                }
                grid.ends.push((place, across));
            }
            for &(a, from, to) in runs {
                let mut p = [0; 3];
                for axis in 0..3 {
                    p[axis] = node(axis, from[axis])? + 1;
                }
                let (k0, k1) = (node(a, from[a])?, node(a, to[a])?);
                for k in k0.min(k1)..=k0.max(k1) {
                    p[a] = k + 1;
                    if k < k0.max(k1) {
                        grid.edges
                            .push(Component::along(true, a).index() * size + space.layout.at(p));
                    }
                    for b in [(a + 1) % 3, (a + 2) % 3] {
                        for qb in [p[b] - 1, p[b]] {
                            if qb < 1 || qb >= space.lines[b].len() {
                                continue;
                            }
                            let length = space.lines[b].h[qb - 1];
                            let weight = wire_weight(length, *radius).ok_or_else(|| {
                                format!(
                                    "wire '{name}' of radius {radius} m is as thick as its cells \
                                     ({length} m): refine the mesh, or make it a tube"
                                )
                            })?;
                            let mut q = p;
                            q[b] = qb;
                            grid.across
                                .push((Component::along(true, b), q, weight, Some(a)));
                            // The far node's edges along the wire, up and
                            // down from it.
                            if weight > 1.0 {
                                let mut far = p;
                                far[b] = if qb < p[b] { qb } else { qb + 1 };
                                for fa in [far[a] - 1, far[a]] {
                                    if fa >= 1 && fa < space.lines[a].len() {
                                        let mut e = far;
                                        e[a] = fa;
                                        grid.outer.push((Component::along(true, a), e, weight));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(grid)
    }

    /// A lossy metal's surface for `material`, if it is one.
    fn surface(&self, material: Option<usize>, weight: f64, length: f64) -> Option<Surface> {
        let material = material?;
        self.materials.axes[0].list[material].metal?;
        Some(Surface {
            material,
            weight,
            length,
            terms: Vec::new(),
        })
    }

    /// The H face of `component` at p, its four edges and its bounds; none
    /// in the PML.
    fn face_at(
        &self,
        space: &Space,
        component: Component,
        p: [usize; 3],
    ) -> Option<(Face, [Edge; 4], [f64; 6])> {
        let lines = &space.lines;
        let strides = space.layout.strides();
        let u = component.axis();
        let (v, w) = ((u + 1) % 3, (u + 2) % 3);
        let lattice = component.lattice();
        let (ev, ew) = (Component::along(true, v), Component::along(true, w));
        let center: [f64; 3] = std::array::from_fn(|a| position(&lines[a], lattice[a], p[a]));
        if (0..3).any(|a| lines[a].pml_depth(center[a]) > 0.0) {
            return None;
        }
        let face = Face {
            u,
            v,
            w,
            at: center[u],
            v_span: (lines[v].nodes[p[v] - 1], lines[v].nodes[p[v]]),
            w_span: (lines[w].nodes[p[w] - 1], lines[w].nodes[p[w]]),
        };
        let mut bounds = [0.0; 6];
        bounds[u] = face.at;
        bounds[u + 3] = face.at;
        (bounds[v], bounds[v + 3]) = face.v_span;
        (bounds[w], bounds[w + 3]) = face.w_span;
        let i = space.layout.at(p);
        let (inv_v, inv_w) = (
            space.inverse[v][Lattice::Cell.index()][p[v]],
            space.inverse[w][Lattice::Cell.index()][p[w]],
        );
        let ((v0, v1), (w0, w1)) = (face.v_span, face.w_span);
        // H ← a H − b (∂_v E_w − ∂_w E_v).
        let edges = [
            Edge {
                component: ew,
                index: i,
                from: face.point(v0, w0),
                to: face.point(v0, w1),
                weight: inv_v,
            },
            Edge {
                component: ew,
                index: i + strides[v],
                from: face.point(v1, w0),
                to: face.point(v1, w1),
                weight: -inv_v,
            },
            Edge {
                component: ev,
                index: i,
                from: face.point(v0, w0),
                to: face.point(v1, w0),
                weight: -inv_w,
            },
            Edge {
                component: ev,
                index: i + strides[w],
                from: face.point(v0, w1),
                to: face.point(v1, w1),
                weight: inv_w,
            },
        ];
        Some((face, edges, bounds))
    }

    /// What `found` makes of each H face outside the PML that a conductor
    /// may touch, with its four edges; with `reach`, also those within
    /// that many of its own sizes of one. In the faces' order, found on
    /// the space's threads.
    fn each_face<T: Send>(
        &self,
        space: &Space,
        reach: f64,
        found: impl Fn(Component, usize, &Face, [Edge; 4]) -> Option<T> + Sync,
    ) -> Vec<T> {
        if self.boxes.is_empty() {
            return Vec::new();
        }
        let n: [usize; 3] = std::array::from_fn(|axis| space.lines[axis].len());
        let mut all = Vec::new();
        for component in Component::H {
            let lattice = component.lattice();
            let planes: Vec<usize> = span(lattice[2], n[2]).collect();
            let results: Vec<Mutex<Vec<T>>> =
                planes.iter().map(|_| Mutex::new(Vec::new())).collect();
            let tasks = (space.pool.threads() * 4).min(planes.len());
            space.pool.run(tasks, &|k| {
                let stretch = k * planes.len() / tasks..(k + 1) * planes.len() / tasks;
                for (&pz, result) in planes[stretch.clone()].iter().zip(&results[stretch]) {
                    let mut kept = Vec::new();
                    for py in span(lattice[1], n[1]) {
                        for px in span(lattice[0], n[0]) {
                            let p = [px, py, pz];
                            if !self.visits(space, component, p, reach) {
                                continue;
                            }
                            let (face, edges, _) = self
                                .face_at(space, component, p)
                                .expect("a face outside the PML");
                            kept.extend(found(component, space.layout.at(p), &face, edges));
                        }
                    }
                    *result.lock().expect("a plane") = kept;
                }
            });
            for result in results {
                all.extend(result.into_inner().expect("a plane"));
            }
        }
        all
    }

    /// Whether [`Self::each_face`] visits the face of `component` at p.
    fn visits(&self, space: &Space, component: Component, p: [usize; 3], reach: f64) -> bool {
        let Some((face, _, mut bounds)) = self.face_at(space, component, p) else {
            return false;
        };
        let size = reach * (face.v_span.1 - face.v_span.0).max(face.w_span.1 - face.w_span.0);
        for a in 0..3 {
            bounds[a] -= size;
            bounds[a + 3] += size;
        }
        self.boxes.iter().any(|o| {
            o[0] <= bounds[3]
                && o[3] >= bounds[0]
                && o[1] <= bounds[4]
                && o[4] >= bounds[1]
                && o[2] <= bounds[5]
                && o[5] >= bounds[2]
        })
    }

    /// The H faces conductors cut, conformal, and the open share of each
    /// edge they cut, by its place.
    ///
    /// A face's row of the update, by Gershgorin's bound, may not pass its
    /// uncut row by `limit` times, or the step would not hold. A face too
    /// small for its open edges borrows area from its neighbors: its H
    /// stands for the circulation around itself and a share of theirs, so
    /// much that its row keeps within the bound (Xiao, Ma and Li's
    /// enlarged-cell technique). The neighbors' own updates do not change,
    /// so no area is invented, which keeps the walls second order where a
    /// floor on the area would not. Only where they cannot lend enough
    /// does the face count as larger. Every edge takes one share in all
    /// its faces.
    fn faces(&self, space: &Space, limit: f64) -> Faces {
        const REACH: f64 = 1.5;
        let size = space.layout.size();
        let layout = space.layout;
        let strides = layout.strides();
        let place = |component: Component, index: usize| component.index() * size + index;
        struct Cut {
            component: Component,
            index: usize,
            face: Face,
            edges: [Edge; 4],
            shares: [f64; 4],
        }
        let mut cuts = self.each_face(space, REACH, |component, index, face, edges| {
            let shares = edges.map(|edge| self.open(edge.from, edge.to));
            shares.iter().any(|&share| share < 1.0).then(|| Cut {
                component,
                index,
                face: face.clone(),
                edges,
                shares,
            })
        });
        let periodic = |axis: usize| matches!(space.lines[axis].ends, [End::Periodic, _]);
        // An edge's place, an edge on a periodic axis' last node, which
        // copies its first, at the first.
        let edge_place = |edge: &Edge| -> usize {
            let k = edge.component.axis();
            let mut p: [usize; 3] = std::array::from_fn(|a| edge.index / strides[a] % layout.s[a]);
            for a in (0..3).filter(|&a| a != k && periodic(a)) {
                if p[a] == space.lines[a].len() {
                    p[a] = 1;
                }
            }
            place(edge.component, layout.at(p))
        };
        // The four faces of an edge: of H along the next axis at p and one
        // back along the one after, and the other way round. An edge on a
        // wall of the grid has only the faces inside it; on a periodic
        // axis' first node, the one back is the last cell.
        let faces_of = |edge: &Edge| -> Vec<(Component, [usize; 3])> {
            let k = edge.component.axis();
            let p: [usize; 3] = std::array::from_fn(|a| edge.index / strides[a] % layout.s[a]);
            let mut faces = Vec::with_capacity(4);
            for (h, back) in [((k + 1) % 3, (k + 2) % 3), ((k + 2) % 3, (k + 1) % 3)] {
                let component = Component::along(false, h);
                let n = space.lines[back].len();
                if p[back] < n {
                    faces.push((component, p));
                }
                if p[back] > 1 || periodic(back) {
                    let mut q = p;
                    q[back] = if p[back] > 1 { p[back] - 1 } else { n - 1 };
                    faces.push((component, q));
                }
            }
            faces
        };
        // An edge on the PML's face also bounds faces in the PML, which
        // step it whole, as Yee's grid does: here it is stepped whole too,
        // its medium carrying its share (ε Δ/ℓ), and the PML goes on with
        // the face's media (`Space::hold_closed_edges`). Weighed apart by
        // its faces, the update would grow.
        // E points of dispersive or varying media, whose own update the
        // borrowed terms cannot join.
        let sites: HashSet<usize> = space
            .sites
            .iter()
            .enumerate()
            .flat_map(|(c, sites)| sites.iter().map(move |site| c * size + site.index))
            .collect();
        let on_pml = |edge: &Edge| {
            faces_of(edge)
                .iter()
                .any(|&(component, q)| self.face_at(space, component, q).is_none())
        };
        struct Prepared {
            component: Component,
            index: usize,
            face: Face,
            edges: [Edge; 4],
            shares: [f64; 4],
            stepped: [f64; 4],
            area: f64,
            inside: Option<usize>,
        }
        // Each cut face's open area, sampled in parallel: the most of
        // setting the walls up, and the same in both plans below.
        let areas: Vec<std::sync::OnceLock<(f64, Option<usize>)>> = (0..cuts.len())
            .map(|_| std::sync::OnceLock::new())
            .collect();
        let chunk = cuts.len().div_ceil(space.pool.threads() * 8).max(1);
        space.pool.run(cuts.len().div_ceil(chunk), &|task| {
            let start = task * chunk;
            for k in start..(start + chunk).min(cuts.len()) {
                if cuts[k].shares.iter().any(|&share| share > 0.0) {
                    let _ = areas[k].set(self.area(&cuts[k].face));
                }
            }
        });
        // The faces are planned twice where strips need caps: first with
        // the edges' own shares, then with the caps the first plan found.
        let mut caps: HashMap<usize, (f64, Option<usize>)> = HashMap::new();
        let mut first = true;
        loop {
            let mut new_caps: HashMap<usize, (f64, Option<usize>)> = HashMap::new();
            let mut cut_shares = HashMap::new();
            let mut taken = HashMap::new();
            let mut prepared = Vec::new();
            for (number, cut) in cuts.iter().enumerate() {
                let Cut {
                    component,
                    index,
                    ref face,
                    ref edges,
                    shares: found,
                } = *cut;
                let (face, edges) = (face.clone(), *edges);
                let shares: [f64; 4] = std::array::from_fn(|k| {
                    found[k].min(
                        caps.get(&edge_place(&edges[k]))
                            .map_or(1.0, |&(cap, _)| cap),
                    )
                });
                let stepped: [f64; 4] = std::array::from_fn(|k| {
                    let edge = &edges[k];
                    if shares[k] > 0.0 && shares[k] < 1.0 && on_pml(edge) {
                        cut_shares.insert(place(edge.component, edge.index), shares[k]);
                        1.0
                    } else {
                        shares[k]
                    }
                });
                for (edge, &share) in edges.iter().zip(&stepped) {
                    if share < 1.0 {
                        taken.insert(place(edge.component, edge.index), share);
                    }
                }
                if shares.iter().all(|&share| share == 1.0) || shares.iter().all(|&s| s == 0.0) {
                    continue;
                }
                // The cuts the caps add come after those sampled first.
                let (area, inside) = areas
                    .get(number)
                    .and_then(|area| area.get().copied())
                    .unwrap_or_else(|| self.area(&face));
                prepared.push(Prepared {
                    component,
                    index,
                    face,
                    edges,
                    shares,
                    stepped,
                    area,
                    inside,
                });
            }
            let row = |edges: &[Edge; 4], stepped: &[f64; 4]| -> (f64, f64) {
                let uncut: f64 = edges.iter().map(|edge| edge.weight.abs()).sum();
                let cut: f64 = edges
                    .iter()
                    .zip(stepped)
                    .map(|(edge, share)| share * edge.weight.abs())
                    .sum();
                (cut, uncut)
            };
            let small = |cut: &Prepared| {
                let (open, uncut) = row(&cut.edges, &cut.shares);
                open > limit * uncut * cut.area
            };
            let by_place: HashMap<usize, usize> = prepared
                .iter()
                .enumerate()
                .map(|(k, cut)| (place(cut.component, cut.index), k))
                .collect();
            // A face's neighbor across its edge k: its edges, their shares and
            // as the update steps them, its open area and its area, m²; none
            // past the grid, in the PML or where it borrows itself.
            type Neighbor = ([Edge; 4], [f64; 4], [f64; 4], f64, f64, usize);
            let neighbor = |cut: &Prepared, k: usize| -> Option<Neighbor> {
                let axis = if k < 2 { cut.face.v } else { cut.face.w };
                let mut q: [usize; 3] =
                    std::array::from_fn(|a| cut.index / strides[a] % layout.s[a]);
                q[axis] = if k.is_multiple_of(2) {
                    q[axis].checked_sub(1)?
                } else {
                    q[axis] + 1
                };
                if q[axis] < 1 || q[axis] >= space.lines[axis].len() {
                    return None;
                }
                let at = layout.at(q);
                let size_of =
                    |face: &Face| (face.v_span.1 - face.v_span.0) * (face.w_span.1 - face.w_span.0);
                match by_place.get(&place(cut.component, at)) {
                    Some(&n) => {
                        let other = &prepared[n];
                        (!small(other) && other.area > 0.0).then(|| {
                            let size = size_of(&other.face);
                            (
                                other.edges,
                                other.shares,
                                other.stepped,
                                other.area,
                                size,
                                at,
                            )
                        })
                    }
                    None => {
                        let (face, edges, _) = self.face_at(space, cut.component, q)?;
                        let shares = edges.map(|edge| self.open(edge.from, edge.to));
                        shares
                            .iter()
                            .all(|&share| share == 1.0)
                            .then(|| (edges, [1.0; 4], [1.0; 4], 1.0, size_of(&face), at))
                    }
                }
            };
            // What each face has lent, by its place; and the E edges' parts.
            let mut lent_of: HashMap<usize, f64> = HashMap::new();
            let mut lending: Vec<(Component, usize, Component, usize, usize, f64)> = Vec::new();
            let mut walls = Vec::new();
            for cut in &prepared {
                let Prepared {
                    component,
                    index,
                    ref face,
                    ref edges,
                    shares,
                    stepped,
                    area,
                    inside,
                } = *cut;
                // A wall on a face's edge leaves no conductor inside it.
                let conductor = inside
                    .or_else(|| {
                        edges
                            .iter()
                            .zip(shares)
                            .filter(|&(_, share)| share < 1.0)
                            .find_map(|(edge, _)| self.along(edge.from, edge.to))
                    })
                    .or_else(|| edges.iter().find_map(|edge| caps.get(&edge_place(edge))?.1));
                // The edges' E lie in the medium outside, alike; the copies on
                // a periodic axis' last node are not stepped.
                // Borrowing goes by the edges' shares, so a face on the PML's,
                // whose edges there are stepped whole, borrows as the faces
                // behind it do; the update takes the stepped ones.
                let (_, uncut) = row(edges, &shares);
                let bound = limit * uncut;
                let list = |edges: &[Edge; 4], shares: [f64; 4]| -> Vec<(Component, usize, f64)> {
                    edges
                        .iter()
                        .zip(shares)
                        .map(|(edge, share)| (edge.component, edge.index, edge.weight * share))
                        .collect()
                };
                let mut terms = list(edges, shares);
                let mut update = list(edges, stepped);
                let mut open = area;
                let mut borrowed = Vec::new();
                let sum = |terms: &[(Component, usize, f64)]| -> f64 {
                    terms.iter().map(|term| term.2.abs()).sum()
                };
                let merged = |terms: &[(Component, usize, f64)],
                              other: &[(Component, usize, f64)],
                              factor: f64| {
                    let mut merged = terms.to_vec();
                    for &(component, index, weight) in other {
                        match merged
                            .iter_mut()
                            .find(|term| term.0 == component && term.1 == index)
                        {
                            Some(term) => term.2 += factor * weight,
                            None => merged.push((component, index, factor * weight)),
                        }
                    }
                    merged
                };
                if sum(&terms) > bound * open {
                    // Too small for its open edges: the face borrows area from
                    // its neighbors, its H standing for the circulation around
                    // the face and that share of theirs (the enlarged-cell
                    // technique). A strip borrows none: its H would mix with
                    // its neighbors' across the wall's run, which a guide's
                    // TEM and TE modes carry, while the caps below take only
                    // the edges along the run, which carry none of them.
                    let strip = |a: usize, b: usize| {
                        (shares[a] - area).abs() < 1e-9 && (shares[b] - area).abs() < 1e-9
                    };
                    let mut order: Vec<usize> = if strip(2, 3) || strip(0, 1) {
                        Vec::new()
                    } else {
                        vec![0, 1, 2, 3]
                    };
                    order.retain(|&k| shares[k] > 0.0);
                    order.sort_by(|&a, &b| shares[b].total_cmp(&shares[a]));
                    let own = (face.v_span.1 - face.v_span.0) * (face.w_span.1 - face.w_span.0);
                    for k in order {
                        if sum(&terms) <= bound * open {
                            break;
                        }
                        let Some((other, other_shares, other_stepped, other_area, size, at)) =
                            neighbor(cut, k)
                        else {
                            continue;
                        };
                        let most =
                            MOST_LENT - lent_of.get(&place(component, at)).copied().unwrap_or(0.0);
                        if most <= 0.0 {
                            continue;
                        }
                        // A face on the PML's face neither borrows nor lends, as faces
                        // in the PML do not: their E edges step in the PML,
                        // which the borrowing faces' part of the update does
                        // not follow, and the fields there grew.
                        let all_on = |list: &[Edge]| list.iter().all(&on_pml);
                        if all_on(edges)
                            || all_on(&other)
                            || other
                                .iter()
                                .any(|edge| sites.contains(&place(edge.component, edge.index)))
                        {
                            continue;
                        }
                        let ratio = size / own;
                        let lent = list(&other, other_shares);
                        let excess = |beta: f64| {
                            sum(&merged(&terms, &lent, beta * ratio))
                                - bound * (open + beta * ratio * other_area)
                        };
                        let beta = if excess(most) <= 0.0 {
                            let (mut lo, mut hi) = (0.0, most);
                            for _ in 0..50 {
                                let mid = (lo + hi) / 2.0;
                                if excess(mid) > 0.0 {
                                    lo = mid;
                                } else {
                                    hi = mid;
                                }
                            }
                            hi
                        } else if excess(most) < excess(0.0) {
                            most
                        } else {
                            continue;
                        };
                        terms = merged(&terms, &lent, beta * ratio);
                        update = merged(&update, &list(&other, other_stepped), beta * ratio);
                        open += beta * ratio * other_area;
                        *lent_of.entry(place(component, at)).or_default() += beta;
                        // Each of the lender's E edges sees β of the
                        // borrower's H in place of as much of the lender's:
                        // its row of the update's curl, transposed, so the
                        // update keeps its energy, on the PML's face too,
                        // where the PML has not begun.
                        for (j, edge) in other.iter().enumerate() {
                            let p: [usize; 3] =
                                std::array::from_fn(|a| edge.index / strides[a] % layout.s[a]);
                            let across = if j < 2 { face.v } else { face.w };
                            let dual = space.inverse[across][Lattice::Node.index()][p[across]];
                            let weight = -edge.weight.signum() * dual * beta;
                            lending.push((
                                edge.component,
                                edge.index,
                                component,
                                index,
                                at,
                                weight,
                            ));
                        }
                        let step = if k % 2 == 0 { -1 } else { 1 };
                        borrowed.push(Borrow {
                            axis: if k < 2 { face.v } else { face.w },
                            step,
                            beta,
                            share: beta * ratio,
                        });
                    }
                    // A strip its neighbors cannot lend enough takes less of the
                    // two edges that run along it, whose other two edges'
                    // shares are its area (so a guide's TEM mode keeps its
                    // speed, as those edges carry none of it); the faces are
                    // then planned again.
                    if first && sum(&terms) > bound * open {
                        let along = if strip(0, 1) {
                            Some([2, 3])
                        } else if strip(2, 3) {
                            Some([0, 1])
                        } else {
                            None
                        };
                        if let Some(along) = along {
                            let weights = edges.map(|edge| edge.weight.abs());
                            let kept = uncut - weights[along[0]] - weights[along[1]];
                            let cap =
                                area * (bound - kept) / (weights[along[0]] + weights[along[1]]);
                            for k in along {
                                let edge = &edges[k];
                                // A face in the PML counts: the PML continues
                                // the face's walls (`Space::hold_closed_edges`).
                                let all = faces_of(edge).len() == 4
                                    && faces_of(edge).iter().all(|&(component, q)| {
                                        self.visits(space, component, q, REACH)
                                            || self.face_at(space, component, q).is_none()
                                    });
                                if all && shares[k] > cap {
                                    let entry =
                                        new_caps.entry(edge_place(edge)).or_insert((1.0, None));
                                    if cap < entry.0 {
                                        *entry = (cap, inside.or(entry.1));
                                    }
                                }
                            }
                        }
                    }
                    // Past what the neighbors lend, it counts as larger.
                    open = open.max(sum(&terms) / bound);
                }
                let terms = update
                    .into_iter()
                    .map(|(component, index, weight)| (component, index, weight / open))
                    .collect();
                // The wall closes the open part's boundary: its length is what
                // the edges' open lengths leave unbalanced.
                let (hv, hw) = (face.v_span.1 - face.v_span.0, face.w_span.1 - face.w_span.0);
                let mut length = ((shares[1] - shares[0]) * hw).hypot((shares[3] - shares[2]) * hv);
                let surface = self.surface(conductor, 0.0, 0.0).map(|surface| {
                    length *= self.tilt(face);
                    Surface {
                        weight: length / (open * hv * hw),
                        length,
                        ..surface
                    }
                });
                walls.push(Wall {
                    component,
                    index,
                    terms,
                    b: 0.0,
                    open,
                    borrowed,
                    surface,
                });
            }
            if !first || new_caps.is_empty() {
                return (walls, taken, cut_shares, lending);
            }
            // The faces whose edges the caps took share no cut otherwise.
            let mut known: HashSet<usize> = cuts
                .iter()
                .map(|cut| place(cut.component, cut.index))
                .collect();
            let capped: Vec<Edge> = cuts
                .iter()
                .flat_map(|cut| cut.edges.iter())
                .filter(|edge| new_caps.contains_key(&edge_place(edge)))
                .cloned()
                .collect();
            for edge in capped {
                for (component, q) in faces_of(&edge) {
                    if !known.insert(place(component, layout.at(q))) {
                        continue;
                    }
                    if let Some((face, edges, _)) = self.face_at(space, component, q) {
                        let shares = edges.map(|edge| self.open(edge.from, edge.to));
                        cuts.push(Cut {
                            component,
                            index: layout.at(q),
                            face,
                            edges,
                            shares,
                        });
                    }
                }
            }
            caps = new_caps;
            first = false;
        }
    }

    /// On the staircase: the H faces next to a lossy metal, whose held
    /// edges are its wall; perfect conductors need nothing.
    fn staircase(&self, space: &Space) -> Vec<Wall> {
        self.each_face(space, 0.0, |component, i, face, edges| {
            let held: Vec<bool> = edges
                .iter()
                .map(|edge| space.entry(edge.component, edge.index).b == 0.0)
                .collect();
            if held.iter().all(|&h| h) || !held.iter().any(|&h| h) {
                return None;
            }
            let conductor = edges
                .iter()
                .zip(&held)
                .filter(|&(_, &h)| h)
                .find_map(|(edge, _)| self.beside(edge.from, edge.to));
            let surface = self.surface(conductor, 0.0, 0.0)?;
            let (hv, hw) = (face.v_span.1 - face.v_span.0, face.w_span.1 - face.w_span.0);
            let side = |k: usize| f64::from(u8::from(held[k]));
            let length = ((side(1) - side(0)) * hw).hypot((side(3) - side(2)) * hv);
            if length == 0.0 {
                return None;
            }
            Some(Wall {
                component,
                index: i,
                terms: edges
                    .iter()
                    .map(|edge| (edge.component, edge.index, edge.weight))
                    .collect(),
                b: 0.0,
                open: 1.0,
                borrowed: Vec::new(),
                surface: Some(Surface {
                    weight: length / (hv * hw),
                    length,
                    ..surface
                }),
            })
        })
    }
}

/// The conformal walls, the open share of each E edge they cut as the
/// update steps it, and as they cut it where the two differ, by its place.
type Faces = (
    Vec<Wall>,
    HashMap<usize, f64>,
    HashMap<usize, f64>,
    Vec<(Component, usize, Component, usize, usize, f64)>,
);

/// An E edge of an H face.
#[derive(Debug, Clone, Copy)]
struct Edge {
    component: Component,
    index: usize,
    from: [f64; 3],
    to: [f64; 3],
    /// The curl's weight on it for an uncut face, 1/m.
    weight: f64,
}

/// A thin wire's weight on an E edge at its node of `length` (m), none
/// where the wire is as thick as its cells. A bare held line reads as a
/// wire of radius R0 = 0.1985 Δ (the lattice's own, as straight wires
/// take it), and its first ring of four faces holds a quarter of μ in
/// its inductance: μ/w there adds the coax's μ/2π ln(R0/r) when
/// 1/w = 1 + (2/π) ln(R0/r).
fn wire_weight(length: f64, radius: f64) -> Option<f64> {
    let ratio = (length / radius).ln();
    (ratio >= 1.0)
        .then(|| 1.0 / (1.0 + 2.0 / std::f64::consts::PI * (ratio - super::oblique::LATTICE_LOG)))
}
