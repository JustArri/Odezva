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

use super::{
    fields::Fields,
    medium::{MU_0, Materials},
    space::{Component, Entry, Lattice, Slab, Space, position, span},
};
use crate::data::material::lossy_metal;

/// Samples along an edge, and per axis over a face, for open shares.
const SAMPLES: usize = 32;
/// How close to the stable limit a cut face's row may come.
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
    /// The wall's length over the face's open area, 1/m.
    weight: f64,
    /// The wall's length across the face, m.
    pub length: f64,
    terms: Vec<Term>,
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
    pub surface: Option<Surface>,
}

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
    /// Indices into `list` of the walls with a surface, in order.
    surfaces: Vec<usize>,
}

impl Walls {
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
        slabs: &[Slab],
    ) -> Result<Self, String> {
        let geometry = Geometry { materials };
        // On the staircase a lossy metal's faces still carry its
        // impedance, at their whole area.
        let mut list = if conformal {
            let layout = space.layout;
            let strides = layout.strides();
            let in_slab = |wall: &Wall| {
                slabs.iter().any(|slab| {
                    let p = wall.index / strides[slab.axis] % layout.s[slab.axis];
                    slab.low <= p && p <= slab.high
                })
            };
            let mut list = geometry.faces(space, MARGIN / (courant * courant));
            if !slabs.is_empty() {
                list.retain(|wall| !in_slab(wall));
                list.extend(geometry.staircase(space).into_iter().filter(in_slab));
            }
            list
        } else {
            geometry.staircase(space)
        };
        let dt = space.dt;
        let size = space.layout.size();
        for wall in &mut list {
            if space.sites[wall.component.index()]
                .iter()
                .any(|site| site.index == wall.index)
            {
                return Err(
                    "a conductor's wall cuts a point of a magnetically dispersive or varying \
                     material, whose update the wall's cannot join; keep such materials a cell \
                     away from conductors"
                        .into(),
                );
            }
            let at = wall.component.index() * size + wall.index;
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
            let place = space.place(Entry {
                a: (1.0 - s - g) / (1.0 + s + g),
                b: 0.0,
                value: entry.value,
                sigma: entry.sigma,
            });
            space.places[at] = place;
            wall.b = base / (1.0 + s + g);
        }
        let surfaces = (0..list.len())
            .filter(|&k| list[k].surface.is_some())
            .collect();
        Ok(Self { list, surfaces })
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
            *last = fields.component(wall.component)[wall.index];
        }
    }

    /// Adds the walls' part of the H update, after the main loop left a′H.
    pub fn apply(&self, state: &mut WallState, fields: &mut Fields) {
        let mut surface = 0;
        for wall in &self.list {
            let curl: f64 = wall
                .terms
                .iter()
                .map(|&(component, index, weight)| weight * fields.component(component)[index])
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
            let value = &mut fields.component_mut(wall.component)[wall.index];
            *value += wall.b * (curl + memory);
            if let Some(found) = &wall.surface {
                let (before, after) = (state.last[surface], *value);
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

/// Where conductors are, sampled.
struct Geometry<'a> {
    materials: &'a Materials,
}

/// A face of an H component: its axes (u, v, w), u its normal, and its
/// spans.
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

impl Geometry<'_> {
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

    /// A conductor on the segment from `from` to `to`, if one.
    fn along(&self, from: [f64; 3], to: [f64; 3]) -> Option<usize> {
        (0..SAMPLES).find_map(|k| {
            let t = (k as f64 + 0.5) / SAMPLES as f64;
            self.conductor(std::array::from_fn(|a| from[a] + t * (to[a] - from[a])))
        })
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

    /// Each H face outside the PML that a conductor may touch, with its
    /// four edges.
    fn each_face(&self, space: &Space, mut found: impl FnMut(Component, usize, &Face, [Edge; 4])) {
        let lines = &space.lines;
        let n: [usize; 3] = std::array::from_fn(|axis| lines[axis].len());
        let strides = space.layout.strides();
        for component in Component::H {
            let u = component.axis();
            let (v, w) = ((u + 1) % 3, (u + 2) % 3);
            let lattice = component.lattice();
            let (ev, ew) = (Component::along(true, v), Component::along(true, w));
            for pz in span(lattice[2], n[2]) {
                for py in span(lattice[1], n[1]) {
                    for px in span(lattice[0], n[0]) {
                        let p = [px, py, pz];
                        let center: [f64; 3] =
                            std::array::from_fn(|a| position(&lines[a], lattice[a], p[a]));
                        if (0..3).any(|a| lines[a].pml_depth(center[a]) > 0.0) {
                            continue;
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
                        if !self.materials.touched(bounds) {
                            continue;
                        }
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
                        found(component, i, &face, edges);
                    }
                }
            }
        }
    }

    /// The H faces conductors cut, conformal: each row floored at `limit`
    /// times its uncut row.
    fn faces(&self, space: &Space, limit: f64) -> Vec<Wall> {
        let mut walls = Vec::new();
        self.each_face(space, |component, i, face, edges| {
            let shares = edges.map(|edge| self.open(edge.from, edge.to));
            if shares.iter().all(|&share| share == 1.0) || shares.iter().all(|&s| s == 0.0) {
                return;
            }
            let (area, inside) = self.area(face);
            // A wall on a face's edge leaves no conductor inside it.
            let conductor = inside.or_else(|| {
                edges
                    .iter()
                    .zip(shares)
                    .filter(|&(_, share)| share < 1.0)
                    .find_map(|(edge, _)| self.along(edge.from, edge.to))
            });
            // The face's row of the update, by Gershgorin's bound, may not
            // pass its uncut row by more than the step leaves: a face
            // whose open part is too small for its open edges counts as
            // larger. The edges' E lie in the medium outside, alike; the
            // copies on a periodic axis' last node are not stepped.
            let uncut: f64 = edges.iter().map(|edge| edge.weight.abs()).sum();
            let cut: f64 = edges
                .iter()
                .zip(shares)
                .map(|(edge, share)| share * edge.weight.abs())
                .sum();
            let open = area.max(cut / (limit * uncut)).min(1.0);
            let terms = edges
                .iter()
                .zip(shares)
                .map(|(edge, share)| (edge.component, edge.index, edge.weight * share / open))
                .collect();
            // The wall closes the open part's boundary: its length is what
            // the edges' open lengths leave unbalanced.
            let (hv, hw) = (face.v_span.1 - face.v_span.0, face.w_span.1 - face.w_span.0);
            let length = ((shares[1] - shares[0]) * hw).hypot((shares[3] - shares[2]) * hv);
            walls.push(Wall {
                component,
                index: i,
                terms,
                b: 0.0,
                surface: self.surface(conductor, length / (open * hv * hw), length),
            });
        });
        walls
    }

    /// On the staircase: the H faces next to a lossy metal, whose held
    /// edges are its wall; perfect conductors need nothing.
    fn staircase(&self, space: &Space) -> Vec<Wall> {
        let mut walls = Vec::new();
        self.each_face(space, |component, i, face, edges| {
            let held: Vec<bool> = edges
                .iter()
                .map(|edge| space.entry(edge.component, edge.index).b == 0.0)
                .collect();
            if held.iter().all(|&h| h) || !held.iter().any(|&h| h) {
                return;
            }
            let conductor = edges
                .iter()
                .zip(&held)
                .filter(|&(_, &h)| h)
                .find_map(|(edge, _)| self.along(edge.from, edge.to));
            let Some(surface) = self.surface(conductor, 0.0, 0.0) else {
                return;
            };
            let (hv, hw) = (face.v_span.1 - face.v_span.0, face.w_span.1 - face.w_span.0);
            let side = |k: usize| f64::from(u8::from(held[k]));
            let length = ((side(1) - side(0)) * hw).hypot((side(3) - side(2)) * hv);
            if length == 0.0 {
                return;
            }
            walls.push(Wall {
                component,
                index: i,
                terms: edges
                    .iter()
                    .map(|edge| (edge.component, edge.index, edge.weight))
                    .collect(),
                b: 0.0,
                surface: Some(Surface {
                    weight: length / (hv * hw),
                    length,
                    ..surface
                }),
            });
        });
        walls
    }
}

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
