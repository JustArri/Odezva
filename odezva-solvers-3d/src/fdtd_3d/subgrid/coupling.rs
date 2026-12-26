//! The solver's fine box in a coarse grid: the fine box is the solver's
//! own `Space`, with every feature of the model; the coarse grid, a second
//! `Space` with the background alone, holds the PML and the boundaries.
//! The coupling is [`super::Subgrid`]'s, in the solver's E and H: a fine
//! E on the box's surface is E_fine = Σ w E_coarse, and a coarse E of the
//! surface takes its own update from the coarse faces outside and the fine
//! faces around the fine edges it feeds, with its mass and theirs lumped.

use super::super::{
    fields::{Fields, Precision, Real, Shell, Visit},
    general::General,
    medium::Values,
    space::{Component, Lattice, NO_SIDE, NONE, Space},
    walls::WallState,
};
use std::collections::HashMap;

/// A raw pointer that tasks write through at disjoint points.
struct Shared<T>(*mut T);

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Shared<T> {}

unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    /// Through the whole value, so closures capture it and not the bare
    /// pointer.
    fn get(self) -> *mut T {
        self.0
    }
}

/// A coarse E of the box's surface.
struct Surface {
    index: usize,
    /// Its mass M, then Δt / (M l): the step per unit of its faces' sum.
    factor: f64,
    /// Its conductance G, lumped as M is.
    conductance: f64,
    /// The coarse H outside around it, each times its sign and dual length.
    faces: Vec<(usize, f64)>,
    /// In the PML, the faces of each derivative it stretches.
    stretched: Vec<Group>,
}

/// A fine E of the box's surface, interpolated from coarse ones.
struct Hanging {
    index: usize,
    /// The fine H inside around it, each times its sign and dual length
    /// (outside the box, its share of the coarse cell too).
    faces: Vec<(usize, f64)>,
    stretched: Vec<Group>,
    /// Per coarse E it reads: its place in the surface list, its weight on
    /// E, and its weight on the voltage, which the transpose takes.
    sources: Vec<(usize, f64, f64)>,
}

/// The faces of one derivative of an E in the PML, stretched as the
/// CPML stretches it there: the sum S of the faces as S/κ + ψ, with
/// ψ ← b ψ + c S/κ.
struct Group {
    b: f64,
    c: f64,
    inverse: f64,
    faces: Vec<(usize, f64)>,
}

/// The stretched groups of a list's rows: each its row, b, c, 1/κ and
/// faces.
#[derive(Default)]
pub(in super::super) struct Stretch {
    pub row: Vec<usize>,
    pub b: Vec<f64>,
    pub c: Vec<f64>,
    pub inverse: Vec<f64>,
    pub faces: Rows,
}

impl Stretch {
    fn of(groups: impl Iterator<Item = (usize, Vec<Group>)>) -> Self {
        let mut stretch = Self::default();
        for (row, list) in groups {
            for group in list {
                stretch.row.push(row);
                stretch.b.push(group.b);
                stretch.c.push(group.c);
                stretch.inverse.push(group.inverse);
                stretch.faces.push(group.faces);
            }
        }
        stretch
    }

    /// Each group's stretched sum of `values` added to `out` at its row,
    /// its ψ in `psi` stepped.
    fn add(&self, values: impl Fn(usize) -> f64, psi: &mut [f64], out: &mut [f64]) {
        for g in 0..self.row.len() {
            let sum = self.faces.row(g).map(|(i, d)| d * values(i)).sum::<f64>() * self.inverse[g];
            psi[g] = self.b[g] * psi[g] + self.c[g] * sum;
            out[self.row[g]] += sum + psi[g];
        }
    }
}

/// An E's faces split into those it takes as they are and, per axis of
/// differentiation in `space`'s PML at node `p`, the stretched ones; each
/// face (index, weight, axis of its difference).
fn split(
    space: &Space,
    p: [usize; 3],
    faces: Vec<(usize, f64, usize)>,
) -> (Vec<(usize, f64)>, Vec<Group>) {
    let mut plain = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut axes = Vec::new();
    for (i, weight, d) in faces {
        let pml = &space.pml[d];
        let (l, at) = (Lattice::Node.index(), p[d] + 1);
        if pml.slab[l][at] == NONE {
            plain.push((i, weight));
            continue;
        }
        let k = match axes.iter().position(|&a| a == d) {
            Some(k) => k,
            None => {
                axes.push(d);
                groups.push(Group {
                    b: pml.b[l][at],
                    c: pml.c[l][at],
                    inverse: 1.0 / pml.kappa[l][at],
                    faces: Vec::new(),
                });
                axes.len() - 1
            }
        };
        groups[k].faces.push((i, weight));
    }
    (plain, groups)
}

/// What couples a fine box to the grid around it: the coarse points the
/// box covers, the coarse E of its surface and the fine E that hang there.
pub(in super::super) struct Coupling {
    pub covered_h: Vec<usize>,
    pub covered_e: Vec<usize>,
    pub surface: Flat,
    pub hanging: Flat,
}

/// The coarse grid around the solver's fine box.
pub(in super::super) struct Outer {
    pub space: Space,
    coupling: Coupling,
    /// With local time steps, the coarse grid's own step's parts.
    local: Option<Local>,
}

/// Local time steps: the coarse grid steps `steps` fine steps at once,
/// the fine box substepping with its surface held, as in
/// `subgrid::local`; the coarse surface's next E solves
/// K x = D (e* + F Pᵀ q₀) each coarse step.
pub(in super::super) struct Local {
    steps: usize,
    /// Per substep, the fine box's H and E points its response to the
    /// surface reaches by then, and a point more; then all it reaches.
    shells: Vec<(Shell, Shell)>,
    pub reached: Shell,
    /// Per surface edge, D = l / F, F its step per unit of its faces'
    /// sum over the coarse step, F itself, and what its E keeps of itself
    /// over the coarse step.
    pub scale: Vec<f64>,
    pub factor: Vec<f64>,
    pub keep: Vec<f64>,
    /// K's rows over the surface, symmetric, and its diagonal.
    system: Rows,
    diagonal: Vec<f64>,
}

/// Points, each with two lists of (index, weight) in compressed rows: a
/// surface's coarse faces and the fine edges it takes (index into the
/// hanging list, voltage weight); a hanging edge's fine faces and the
/// coarse edges it reads (index into the surface list, E weight).
pub(in super::super) struct Flat {
    pub index: Vec<usize>,
    /// A surface edge's step per unit of its faces' sum at the fine time
    /// step, Δt / ((M + G Δt/2) l), and what its E keeps of itself,
    /// (M − G Δt/2) / (M + G Δt/2).
    pub factor: Vec<f64>,
    pub keep: Vec<f64>,
    /// A surface edge's G Δt / 2M at the fine time step.
    loss: Vec<f64>,
    pub faces: Rows,
    pub links: Rows,
    pub stretch: Stretch,
}

#[derive(Default)]
pub(in super::super) struct Rows {
    start: Vec<u32>,
    at: Vec<u32>,
    weight: Vec<f64>,
}

impl Rows {
    fn push(&mut self, row: impl IntoIterator<Item = (usize, f64)>) {
        if self.start.is_empty() {
            self.start.push(0);
        }
        for (at, weight) in row {
            self.at.push(at as u32);
            self.weight.push(weight);
        }
        self.start.push(self.at.len() as u32);
    }

    #[inline]
    pub fn row(&self, k: usize) -> impl Iterator<Item = (usize, f64)> + '_ {
        let range = self.start[k] as usize..self.start[k + 1] as usize;
        self.at[range.clone()]
            .iter()
            .zip(&self.weight[range])
            .map(|(&at, &weight)| (at as usize, weight))
    }
}

/// One run's coarse fields.
pub(in super::super) struct OuterRun {
    pub fields: Fields,
    general: General,
    walls: WallState,
    before: Vec<f64>,
    pull: Vec<f64>,
    /// With local time steps: the fine box's response to a change of its
    /// held surface, the fine faces' part at the last half step and its
    /// running trapezoid sum, the surface's E as the coarse faces alone
    /// step it, its next E as foreseen, and its E a coarse step back.
    response: Option<Fields>,
    last: Vec<f64>,
    sum: Vec<f64>,
    star: Vec<f64>,
    next: Vec<f64>,
    previous: Vec<f64>,
    /// In the PML, the stretched groups' ψ of the surface and of the
    /// hanging edges, and the surface's stretched sums of a step.
    psi_surface: Vec<f64>,
    psi_hanging: Vec<f64>,
    stretched: Vec<f64>,
}

/// A point's index in all six components' array: node p (as the lines
/// number them) sits at array point p + 1 along each axis.
fn index(space: &Space, component: Component, p: [usize; 3]) -> usize {
    component.index() * space.layout.size() + space.layout.at([p[0] + 1, p[1] + 1, p[2] + 1])
}

fn others(axis: usize) -> (usize, usize) {
    ((axis + 1) % 3, (axis + 2) % 3)
}

impl Outer {
    /// The coupling of `coarse` to `fine`, as `Coupling::new` makes it.
    pub fn new(
        coarse: Space,
        fine: &Space,
        origin: [usize; 3],
        extent: [usize; 3],
        materials: (&[[Values; 3]], usize),
    ) -> Result<Self, String> {
        let coupling = Coupling::new(&coarse, fine, origin, extent, materials)?;
        Ok(Self {
            space: coarse,
            coupling,
            local: None,
        })
    }
}

impl Coupling {
    /// Couples `coarse` to `fine`, whose lines run from coarse node
    /// `origin` over `extent` coarse cells per axis, each coarse line
    /// there a fine line too. Each E of the surface takes the ε and σ of
    /// the material at it, from `values` by the grids' sides, `background`
    /// where they name none; one held in a conductor is held on both grids.
    pub fn new(
        coarse: &Space,
        fine: &Space,
        origin: [usize; 3],
        extent: [usize; 3],
        (values, background): (&[[Values; 3]], usize),
    ) -> Result<Self, String> {
        let material = |space: &Space, component: Component, i: usize| {
            let side = space.sides[i];
            let m = if side == NO_SIDE {
                background
            } else {
                side as usize
            };
            values[m][component.axis()]
        };
        let cl = &coarse.lines;
        let fl = &fine.lines;
        let cn: [usize; 3] = std::array::from_fn(|a| cl[a].len());
        let fnodes: [usize; 3] = std::array::from_fn(|a| fl[a].len());
        let end: [usize; 3] = std::array::from_fn(|a| origin[a] + extent[a]);
        // The faces of the domain the box reaches: no surface there.
        let low: [bool; 3] = std::array::from_fn(|a| origin[a] == 0);
        let high: [bool; 3] = std::array::from_fn(|a| end[a] + 1 == cn[a]);
        // Per axis and fine node: the coarse node it lies on, or the coarse
        // cell it lies in and where in it.
        let mut node_of: [Vec<Result<usize, (usize, f64)>>; 3] = Default::default();
        for a in 0..3 {
            if (!low[a] && origin[a] < 2) || (!high[a] && end[a] + 2 >= cn[a]) {
                return Err("the fine box keeps two coarse cells from the domain's faces".into());
            }
            let scale = cl[a].nodes[end[a]] - cl[a].nodes[origin[a]];
            let mut c = origin[a];
            for &x in &fl[a].nodes {
                while c < end[a] && cl[a].nodes[c + 1] <= x + 1e-9 * scale {
                    c += 1;
                }
                if (cl[a].nodes[c] - x).abs() <= 1e-9 * scale {
                    node_of[a].push(Ok(c));
                } else {
                    let (x0, x1) = (cl[a].nodes[c], cl[a].nodes[c + 1]);
                    node_of[a].push(Err((c, (x - x0) / (x1 - x0))));
                }
            }
            if node_of[a].first() != Some(&Ok(origin[a])) || node_of[a].last() != Some(&Ok(end[a]))
            {
                return Err("the fine box's faces lie off the coarse lines".into());
            }
        }
        let cell_in = |a: usize, c: usize| (origin[a]..end[a]).contains(&c);
        let node_in = |a: usize, p: usize| (origin[a]..=end[a]).contains(&p);
        let covered_cell = |c: [usize; 3]| (0..3).all(|a| cell_in(a, c[a]));
        // A coarse face beside a covered cell: across `v` at node q.
        let face_covered = |v: usize, q: [usize; 3]| {
            let (t1, t2) = others(v);
            node_in(v, q[v]) && cell_in(t1, q[t1]) && cell_in(t2, q[t2])
        };

        let mut covered_h = Vec::new();
        let mut covered_e = Vec::new();
        let mut surface = Vec::new();
        let mut slot_of = HashMap::new();
        for a in 0..3 {
            let (u, v) = others(a);
            for z in origin[2].saturating_sub(1)..=end[2] {
                for y in origin[1].saturating_sub(1)..=end[1] {
                    for x in origin[0].saturating_sub(1)..=end[0] {
                        let p = [x, y, z];
                        if face_covered(a, p) {
                            covered_h.push(index(coarse, Component::along(false, a), p));
                        }
                        if !(cell_in(a, p[a]) && node_in(u, p[u]) && node_in(v, p[v])) {
                            continue;
                        }
                        let e = index(coarse, Component::along(true, a), p);
                        let inner =
                            |t: usize| (p[t] > origin[t] || low[t]) && (p[t] < end[t] || high[t]);
                        if inner(u) && inner(v) {
                            covered_e.push(e);
                            continue;
                        }
                        // On the domain's face the grids hold it, at a wall
                        // or behind the PML.
                        let edge = |t: usize| (low[t] && p[t] == 0) || (high[t] && p[t] == end[t]);
                        if edge(u) || edge(v) {
                            continue;
                        }
                        let at = material(coarse, Component::along(true, a), e);
                        if at.pec {
                            // Held at 0 on both grids: no unknown.
                            continue;
                        }
                        let length = cl[a].h[p[a]];
                        let (mut mass, mut conductance) = (0.0, 0.0);
                        for (du, dv) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let mut c = p;
                            c[u] -= du;
                            c[v] -= dv;
                            if !covered_cell(c) {
                                let volume = cl[0].h[c[0]] * cl[1].h[c[1]] * cl[2].h[c[2]];
                                mass += at.eps * volume / 4.0 / (length * length);
                                conductance += at.sigma * volume / 4.0 / (length * length);
                            }
                        }
                        let mut faces = Vec::new();
                        // A face normal to v differs along u, and the other
                        // way round.
                        let mut face = |normal: usize, q: [usize; 3], sign: f64| {
                            if !face_covered(normal, q) {
                                let dual = cl[normal].dual[q[normal]];
                                let h = index(coarse, Component::along(false, normal), q);
                                let along = if normal == v { u } else { v };
                                faces.push((h, sign * dual, along));
                            }
                        };
                        let mut q = p;
                        face(v, q, 1.0);
                        q[u] -= 1;
                        face(v, q, -1.0);
                        face(u, p, -1.0);
                        let mut q = p;
                        q[v] -= 1;
                        face(u, q, 1.0);
                        let (faces, stretched) = split(coarse, p, faces);
                        slot_of.insert(e, surface.len());
                        surface.push(Surface {
                            index: e,
                            factor: mass,
                            conductance,
                            faces,
                            stretched,
                        });
                    }
                }
            }
        }

        let mut hanging = Vec::new();
        for a in 0..3 {
            let (u, v) = others(a);
            for z in 0..fnodes[2] {
                for y in 0..fnodes[1] {
                    for x in 0..fnodes[0] {
                        let p = [x, y, z];
                        let on = |t: usize| {
                            (p[t] == 0 && !low[t]) || (p[t] + 1 == fnodes[t] && !high[t])
                        };
                        if p[a] + 1 >= fnodes[a] || !(on(u) || on(v)) {
                            continue;
                        }
                        // On the domain's face the fine box holds it itself.
                        let edge =
                            |t: usize| (low[t] && p[t] == 0) || (high[t] && p[t] + 1 == fnodes[t]);
                        if edge(u) || edge(v) {
                            continue;
                        }
                        let own = index(fine, Component::along(true, a), p);
                        let at = material(fine, Component::along(true, a), own);
                        if at.pec {
                            // Held at 0 in the fine box: it reads nothing.
                            continue;
                        }
                        // The fine faces around it, inside the box.
                        let dual = |t: usize, j: usize| {
                            let mut d = fl[t].dual[j];
                            if j == 0 && !low[t] {
                                d += cl[t].h[origin[t] - 1] / 2.0;
                            }
                            if j + 1 == fnodes[t] && !high[t] {
                                d += cl[t].h[end[t]] / 2.0;
                            }
                            d
                        };
                        // Each with the axis its difference runs along.
                        let mut faces = Vec::new();
                        if p[u] + 1 < fnodes[u] {
                            faces.push((
                                index(fine, Component::along(false, v), p),
                                dual(v, p[v]),
                                u,
                            ));
                        }
                        if p[u] > 0 {
                            let mut q = p;
                            q[u] -= 1;
                            faces.push((
                                index(fine, Component::along(false, v), q),
                                -dual(v, p[v]),
                                u,
                            ));
                        }
                        if p[v] + 1 < fnodes[v] {
                            faces.push((
                                index(fine, Component::along(false, u), p),
                                -dual(u, p[u]),
                                v,
                            ));
                        }
                        if p[v] > 0 {
                            let mut q = p;
                            q[v] -= 1;
                            faces.push((
                                index(fine, Component::along(false, u), q),
                                dual(u, p[u]),
                                v,
                            ));
                        }
                        let (faces, stretched) = split(fine, p, faces);
                        let length = fl[a].h[p[a]];
                        let (mut mass, mut conductance) = (0.0, 0.0);
                        for (du, dv) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                            let (Some(cu), Some(cv)) = (p[u].checked_sub(du), p[v].checked_sub(dv))
                            else {
                                continue;
                            };
                            if cu + 1 >= fnodes[u] || cv + 1 >= fnodes[v] {
                                continue;
                            }
                            let mut c = p;
                            c[u] = cu;
                            c[v] = cv;
                            let volume = fl[0].h[c[0]] * fl[1].h[c[1]] * fl[2].h[c[2]];
                            mass += at.eps * volume / 4.0 / (length * length);
                            conductance += at.sigma * volume / 4.0 / (length * length);
                        }
                        // The coarse edge along `a` it lies on, and across.
                        let along = match node_of[a][p[a]] {
                            Ok(c) => c,
                            Err((c, _)) => c,
                        };
                        let fraction = length / cl[a].h[along];
                        let weights = |t: usize| -> Vec<(usize, f64)> {
                            match node_of[t][p[t]] {
                                Ok(c) => vec![(c, 1.0)],
                                Err((c, s)) => vec![(c, 1.0 - s), (c + 1, s)],
                            }
                        };
                        let mut sources = Vec::new();
                        for (n1, w1) in weights(u) {
                            for (n2, w2) in weights(v) {
                                let mut at = [0; 3];
                                at[a] = along;
                                at[u] = n1;
                                at[v] = n2;
                                let e = index(coarse, Component::along(true, a), at);
                                // A coarse edge held in a conductor reads 0.
                                let Some(&slot) = slot_of.get(&e) else {
                                    if material(coarse, Component::along(true, a), e).pec {
                                        continue;
                                    }
                                    return Err(
                                        "a fine edge of the surface reads no coarse one".into()
                                    );
                                };
                                let w = w1 * w2;
                                sources.push((slot, w, fraction * w));
                            }
                        }
                        let total: f64 = sources.iter().map(|s| s.2).sum();
                        for &(slot, _, weight) in &sources {
                            surface[slot].factor += mass * weight * total;
                            surface[slot].conductance += conductance * weight * total;
                        }
                        hanging.push(Hanging {
                            index: own,
                            faces,
                            stretched,
                            sources,
                        });
                    }
                }
            }
        }
        // The surface's own updates replace the grids' there, so nothing
        // else may change them: no wall, no thin wire, no general update.
        let general = |space: &Space| -> std::collections::HashSet<usize> {
            let size = space.layout.size();
            Component::ALL
                .iter()
                .flat_map(|c| {
                    space.sites[c.index()]
                        .iter()
                        .map(move |site| c.index() * size + site.index)
                })
                .chain(space.walls.changed())
                .collect()
        };
        let (coarse_sites, fine_sites) = (general(coarse), general(fine));
        let plain = |space: &Space, i: usize| {
            let sites = if std::ptr::eq(space, fine) {
                &fine_sites
            } else {
                &coarse_sites
            };
            !sites.contains(&i)
        };
        let lent =
            |space: &Space, faces: &[(usize, f64)]| faces.iter().all(|&(i, _)| plain(space, i));
        if !surface
            .iter()
            .all(|s| plain(coarse, s.index) && lent(coarse, &s.faces))
            || !hanging
                .iter()
                .all(|h| plain(fine, h.index) && lent(fine, &h.faces))
        {
            return Err(
                "the fine box's surface cuts a conductor's wall, a thin wire or a \
                        dispersive or varying material"
                    .into(),
            );
        }
        let dt = fine.dt;
        let mut losses = Vec::with_capacity(surface.len());
        for s in &mut surface {
            let a = (s.index / coarse.layout.size()) % 3;
            let p = coarse.layout.point(s.index % coarse.layout.size());
            let length = cl[a].h[p[a] - 1];
            losses.push(s.conductance * dt / (2.0 * s.factor));
            s.factor = dt / (s.factor * length);
        }
        let mut takes: Vec<Vec<(usize, f64)>> = vec![Vec::new(); surface.len()];
        for (k, h) in hanging.iter().enumerate() {
            for &(slot, _, weight) in &h.sources {
                takes[slot].push((k, weight));
            }
        }
        let mut flat_surface = Flat {
            index: Vec::new(),
            factor: Vec::new(),
            keep: Vec::new(),
            loss: Vec::new(),
            faces: Rows::default(),
            links: Rows::default(),
            stretch: Stretch::of(
                surface
                    .iter_mut()
                    .enumerate()
                    .map(|(k, s)| (k, std::mem::take(&mut s.stretched))),
            ),
        };
        for ((s, takes), loss) in surface.into_iter().zip(takes).zip(losses) {
            flat_surface.index.push(s.index);
            flat_surface.factor.push(s.factor / (1.0 + loss));
            flat_surface.keep.push((1.0 - loss) / (1.0 + loss));
            flat_surface.loss.push(loss);
            flat_surface.faces.push(s.faces);
            flat_surface.links.push(takes);
        }
        let mut flat_hanging = Flat {
            index: Vec::new(),
            factor: Vec::new(),
            keep: Vec::new(),
            loss: Vec::new(),
            faces: Rows::default(),
            links: Rows::default(),
            stretch: Stretch::of(
                hanging
                    .iter_mut()
                    .enumerate()
                    .map(|(k, h)| (k, std::mem::take(&mut h.stretched))),
            ),
        };
        for h in hanging {
            flat_hanging.index.push(h.index);
            flat_hanging.faces.push(h.faces);
            flat_hanging
                .links
                .push(h.sources.iter().map(|&(slot, w, _)| (slot, w)));
        }
        Ok(Self {
            covered_h,
            covered_e,
            surface: flat_surface,
            hanging: flat_hanging,
        })
    }
}

impl Outer {
    pub fn run(&self, general: General, fine: &Space, precision: Precision) -> OuterRun {
        let (ns, nh) = (
            self.coupling.surface.index.len(),
            self.coupling.hanging.index.len(),
        );
        OuterRun {
            fields: Fields::new(&self.space, Precision::Double),
            general,
            walls: self.space.walls.state(),
            before: vec![0.0; ns],
            pull: vec![0.0; nh],
            response: self.local.as_ref().map(|_| Fields::new(fine, precision)),
            last: vec![0.0; nh],
            sum: vec![0.0; nh],
            star: vec![0.0; ns],
            next: vec![0.0; ns],
            previous: vec![0.0; ns],
            psi_surface: vec![0.0; self.coupling.surface.stretch.row.len()],
            psi_hanging: vec![0.0; self.coupling.hanging.stretch.row.len()],
            stretched: vec![0.0; ns],
        }
    }

    /// Before the fine box's H step `n`: with local time steps, at the
    /// start of a coarse step, the coarse grid's whole step but the
    /// surface's fine part, and the fine surface held at the mean of its E
    /// now and next as foreseen; `step_e` corrects both at the end.
    pub fn begin(&self, run: &mut OuterRun, fine: &mut Fields, n: usize) -> Result<(), String> {
        let Some(local) = &self.local else {
            return Ok(());
        };
        if !n.is_multiple_of(local.steps) {
            return Ok(());
        }
        self.coarse_h(run)?;
        let coarse = run.fields.doubles_mut();
        for (before, &i) in run.before.iter_mut().zip(&self.coupling.surface.index) {
            *before = coarse[i];
        }
        run.fields.update_e(&self.space, &mut run.general, |_| {})?;
        let coarse = run.fields.doubles_mut();
        for &i in &self.coupling.covered_e {
            coarse[i] = 0.0;
        }
        for k in 0..self.coupling.surface.index.len() {
            let outside: f64 = self
                .coupling
                .surface
                .faces
                .row(k)
                .map(|(i, d)| d * coarse[i])
                .sum();
            run.star[k] = local.keep[k] * run.before[k] + local.factor[k] * outside;
            run.next[k] = 2.0 * run.before[k] - run.previous[k];
        }
        run.previous.clone_from(&run.before);
        let mean: Vec<f64> = run
            .before
            .iter()
            .zip(&run.next)
            .map(|(a, b)| 0.5 * (a + b))
            .collect();
        self.coupling.hold(fine, &self.coupling.spread(&mean));
        for (sum, &last) in run.sum.iter_mut().zip(&run.last) {
            *sum = 0.5 * last;
        }
        Ok(())
    }

    /// After the fine box's H step `n`.
    pub fn step_h(&self, run: &mut OuterRun, fine: &mut Fields) -> Result<(), String> {
        if self.local.is_none() {
            return self.coarse_h(run);
        }
        self.coupling.pulls(&self.space.pool, fine, &mut run.pull);
        for (sum, &pull) in run.sum.iter_mut().zip(&run.pull) {
            *sum += pull;
        }
        Ok(())
    }

    /// Steps the coarse H, holding the faces the box covers at 0.
    fn coarse_h(&self, run: &mut OuterRun) -> Result<(), String> {
        run.fields
            .update_h(&self.space, &mut run.general, &mut run.walls, |_| {})?;
        let coarse = run.fields.doubles_mut();
        for &i in &self.coupling.covered_h {
            coarse[i] = 0.0;
        }
        Ok(())
    }

    /// After the fine box's E step `n`: the coarse E with the fine H
    /// stepped, then the fine E of the surface set from it. With local
    /// time steps, at a coarse step's end: the surface's next E solved
    /// for, the fine box's response to the difference from the foreseen
    /// one added to it, and the surface's E from the fine faces' part
    /// averaged over the step.
    pub fn step_e(
        &self,
        run: &mut OuterRun,
        fine_space: &Space,
        fine: &mut Fields,
        n: usize,
    ) -> Result<(), String> {
        let Some(local) = &self.local else {
            return self.shared_e(run, fine);
        };
        if n % local.steps + 1 != local.steps {
            return Ok(());
        }
        let steps = local.steps as f64;
        let ns = self.coupling.surface.index.len();
        let mut averaged = vec![0.0; run.sum.len()];
        for ((average, sum), (last, &pull)) in averaged
            .iter_mut()
            .zip(&run.sum)
            .zip(run.last.iter_mut().zip(&run.pull))
        {
            *average = (sum - 0.5 * pull) / steps;
            *last = pull;
        }
        let gathered = self.coupling.gather(&averaged);
        // (I − A/2) x = e* + F Pᵀ q − A x̂/2 for x̂ foreseen, times D:
        // K x = D (e* + F Pᵀ q − x̂) + K x̂.
        let foreseen = run.next.clone();
        let mut kx = vec![0.0; ns];
        local.apply(&self.space.pool, &foreseen, &mut kx);
        let rhs: Vec<f64> = (0..ns)
            .map(|k| {
                let x = run.star[k] + local.factor[k] * gathered[k] - foreseen[k];
                local.scale[k] * x + kx[k]
            })
            .collect();
        let mut x = foreseen.clone();
        local.solve(&self.space.pool, &rhs, &mut x);
        let change: Vec<f64> = x
            .iter()
            .zip(&foreseen)
            .map(|(x, f)| 0.5 * (x - f))
            .collect();
        let mut response = run.response.take().expect("a response grid");
        let (pulled, last) = self.coupling.respond(
            &self.space.pool,
            local,
            fine_space,
            &mut response,
            &self.coupling.spread(&change),
        );
        response.drain_shell(fine, fine_space, &local.reached);
        run.response = Some(response);
        for k in 0..averaged.len() {
            averaged[k] += pulled[k];
            run.last[k] += last[k];
        }
        let gathered = self.coupling.gather(&averaged);
        let coarse = run.fields.doubles_mut();
        for (k, &i) in self.coupling.surface.index.iter().enumerate() {
            coarse[i] = run.star[k] + local.factor[k] * gathered[k];
        }
        Ok(())
    }

    fn shared_e(&self, run: &mut OuterRun, fine: &mut Fields) -> Result<(), String> {
        let coarse = run.fields.doubles_mut();
        for (before, &i) in run.before.iter_mut().zip(&self.coupling.surface.index) {
            *before = coarse[i];
        }
        run.fields.update_e(&self.space, &mut run.general, |_| {})?;
        // Each fine edge's faces, as Cᵀ M_ν b there, then the coarse
        // surface's own update, then the fine surface from it; each pass
        // in stretches over the threads, which write disjoint points.
        let pool = &self.space.pool;
        let tasks = pool.threads().max(1);
        self.coupling.pulls(&self.space.pool, fine, &mut run.pull);
        self.coupling
            .stretched_pulls(fine, &mut run.psi_hanging, &mut run.pull);
        let coarse = run.fields.doubles_mut();
        let surface = &self.coupling.surface;
        for &row in &surface.stretch.row {
            run.stretched[row] = 0.0;
        }
        surface
            .stretch
            .add(|i| coarse[i], &mut run.psi_surface, &mut run.stretched);
        {
            let (pull, before, stretched) = (&run.pull, &run.before, &run.stretched);
            let out = Shared(coarse.as_mut_ptr());
            let length = coarse.len();
            let n = surface.index.len();
            pool.run(tasks, &|t| {
                // SAFETY: the surface's points are distinct, each written by
                // one task, and the faces read are H, which no task writes.
                let coarse = unsafe { std::slice::from_raw_parts(out.get(), length) };
                for k in t * n / tasks..(t + 1) * n / tasks {
                    let outside: f64 = surface
                        .faces
                        .row(k)
                        .map(|(i, d)| d * coarse[i])
                        .sum::<f64>()
                        + stretched[k];
                    let inside: f64 = surface.links.row(k).map(|(h, w)| w * pull[h]).sum();
                    let value =
                        surface.keep[k] * before[k] + surface.factor[k] * (outside + inside);
                    unsafe { *out.get().add(surface.index[k]) = value };
                }
            });
        }
        for &i in &self.coupling.covered_e {
            coarse[i] = 0.0;
        }
        struct Set<'a>(&'a Outer, &'a [f64], usize);
        impl Visit for Set<'_> {
            type Out = ();
            fn visit<T: Real>(self, values: &mut [T]) {
                let Set(outer, coarse, tasks) = self;
                let (hanging, surface) = (&outer.coupling.hanging, &outer.coupling.surface);
                let out = Shared(values.as_mut_ptr());
                let n = hanging.index.len();
                outer.space.pool.run(tasks, &|t| {
                    for k in t * n / tasks..(t + 1) * n / tasks {
                        let value: f64 = hanging
                            .links
                            .row(k)
                            .map(|(slot, w)| w * coarse[surface.index[slot]])
                            .sum();
                        // SAFETY: the hanging edges are distinct points.
                        unsafe { *out.get().add(hanging.index[k]) = T::of(value) };
                    }
                });
            }
        }
        fine.visit(Set(self, coarse, tasks));
        Ok(())
    }

    pub fn energy(&self, run: &OuterRun) -> f64 {
        run.fields.energy(&self.space, &run.general)
    }

    /// Points per step: the coarse grid's, for the log.
    pub fn points(&self) -> usize {
        self.space.points()
    }

    /// The coupling's size, for the log.
    pub fn describe(&self) -> String {
        let lines = |space: &Space| {
            space
                .lines
                .iter()
                .map(|line| line.len().to_string())
                .collect::<Vec<_>>()
                .join(" × ")
        };
        format!(
            "coarse lines {}, {} coarse and {} fine edges on the surface",
            lines(&self.space),
            self.coupling.surface.index.len(),
            self.coupling.hanging.index.len()
        )
    }
}

/// The coupling's lists for the GPU: indices in `words`, weights in
/// `weights`, and where each list starts in them, named as the shader
/// names them.
pub(in super::super) struct GpuLists {
    pub words: Vec<u32>,
    pub weights: Vec<f32>,
    pub constants: Vec<(&'static str, usize)>,
}

impl Outer {
    pub fn gpu_lists(&self) -> GpuLists {
        let mut words: Vec<u32> = Vec::new();
        let mut weights: Vec<f32> = Vec::new();
        let mut constants = Vec::new();
        let mut put = |name: &'static str, list: Vec<u32>, words: &mut Vec<u32>| {
            constants.push((name, words.len()));
            words.extend(list);
        };
        let indices = |list: &[usize]| list.iter().map(|&i| i as u32).collect::<Vec<_>>();
        put("CH_AT", indices(&self.coupling.covered_h), &mut words);
        put("CE_AT", indices(&self.coupling.covered_e), &mut words);
        let names = [
            [
                "S_INDEX_AT",
                "S_FACE_START_AT",
                "S_FACE_AT",
                "S_LINK_START_AT",
                "S_LINK_AT",
            ],
            [
                "H_INDEX_AT",
                "H_FACE_START_AT",
                "H_FACE_AT",
                "H_LINK_START_AT",
                "H_LINK_AT",
            ],
        ];
        for (names, flat) in names
            .into_iter()
            .zip([&self.coupling.surface, &self.coupling.hanging])
        {
            put(names[0], indices(&flat.index), &mut words);
            put(names[1], flat.faces.start.clone(), &mut words);
            put(names[2], flat.faces.at.clone(), &mut words);
            put(names[3], flat.links.start.clone(), &mut words);
            put(names[4], flat.links.at.clone(), &mut words);
        }
        // Per row, its stretched groups; per group its faces, b, c and 1/κ.
        // ψ lies in its own buffer, the surface's groups first.
        for (prefix, flat) in [("S", &self.coupling.surface), ("H", &self.coupling.hanging)] {
            let stretch = &flat.stretch;
            let mut start = vec![0u32; flat.index.len() + 1];
            for &row in &stretch.row {
                start[row + 1] += 1;
            }
            for k in 0..flat.index.len() {
                start[k + 1] += start[k];
            }
            let names: [&'static str; 3] = match prefix {
                "S" => ["S_GROUP_START_AT", "S_GFACE_START_AT", "S_GFACE_AT"],
                _ => ["H_GROUP_START_AT", "H_GFACE_START_AT", "H_GFACE_AT"],
            };
            put(names[0], start, &mut words);
            let face_start = match stretch.faces.start.is_empty() {
                true => vec![0],
                false => stretch.faces.start.clone(),
            };
            put(names[1], face_start, &mut words);
            put(names[2], stretch.faces.at.clone(), &mut words);
        }
        let mut put_weights = |name: &'static str, list: &[f64]| {
            constants.push((name, weights.len()));
            weights.extend(list.iter().map(|&w| w as f32));
        };
        put_weights("S_FACTOR_AT", &self.coupling.surface.factor);
        put_weights("S_KEEP_AT", &self.coupling.surface.keep);
        put_weights("S_FACE_W_AT", &self.coupling.surface.faces.weight);
        put_weights("S_LINK_W_AT", &self.coupling.surface.links.weight);
        put_weights("H_FACE_W_AT", &self.coupling.hanging.faces.weight);
        put_weights("H_LINK_W_AT", &self.coupling.hanging.links.weight);
        for (names, stretch) in [
            (
                ["S_GFACE_W_AT", "S_GB_AT", "S_GC_AT", "S_GI_AT"],
                &self.coupling.surface.stretch,
            ),
            (
                ["H_GFACE_W_AT", "H_GB_AT", "H_GC_AT", "H_GI_AT"],
                &self.coupling.hanging.stretch,
            ),
        ] {
            put_weights(names[0], &stretch.faces.weight);
            put_weights(names[1], &stretch.b);
            put_weights(names[2], &stretch.c);
            put_weights(names[3], &stretch.inverse);
        }
        constants.extend([
            ("CH", self.coupling.covered_h.len()),
            ("CE", self.coupling.covered_e.len()),
            ("NS", self.coupling.surface.index.len()),
            ("NH", self.coupling.hanging.index.len()),
            ("NGS", self.coupling.surface.stretch.row.len()),
            ("NGH", self.coupling.hanging.stretch.row.len()),
        ]);
        GpuLists {
            words,
            weights,
            constants,
        }
    }
}

impl Coupling {
    /// Each fine edge of the surface's faces, as Cᵀ M_ν b there, into `out`.
    pub fn pulls(&self, pool: &odezva_fdtd::pool::Pool, fine: &mut Fields, out: &mut [f64]) {
        let tasks = pool.threads().max(1);
        struct Sums<'a>(&'a Flat, Shared<f64>, &'a odezva_fdtd::pool::Pool, usize);
        impl Visit for Sums<'_> {
            type Out = ();
            fn visit<T: Real>(self, values: &mut [T]) {
                let Sums(hanging, pull, pool, tasks) = self;
                let values = &*values;
                let n = hanging.index.len();
                pool.run(tasks, &|t| {
                    for k in t * n / tasks..(t + 1) * n / tasks {
                        let sum = hanging
                            .faces
                            .row(k)
                            .map(|(i, d)| d * values[i].wide())
                            .sum();
                        // SAFETY: each task writes its own stretch of k.
                        unsafe { *pull.get().add(k) = sum };
                    }
                });
            }
        }
        fine.visit(Sums(&self.hanging, Shared(out.as_mut_ptr()), pool, tasks));
    }

    /// In the PML, the hanging edges' stretched sums added to `out`, their
    /// ψ in `psi` stepped.
    fn stretched_pulls(&self, fine: &mut Fields, psi: &mut [f64], out: &mut [f64]) {
        if self.hanging.stretch.row.is_empty() {
            return;
        }
        struct Add<'a>(&'a Stretch, &'a mut [f64], &'a mut [f64]);
        impl Visit for Add<'_> {
            type Out = ();
            fn visit<T: Real>(self, values: &mut [T]) {
                let Add(stretch, psi, out) = self;
                stretch.add(|i| values[i].wide(), psi, out);
            }
        }
        fine.visit(Add(&self.hanging.stretch, psi, out));
    }

    /// Whether the surface lies partly in the PML.
    pub fn stretched(&self) -> bool {
        !self.surface.stretch.row.is_empty() || !self.hanging.stretch.row.is_empty()
    }

    /// Holds the fine edges of the surface at `values`.
    pub fn hold(&self, fine: &mut Fields, values: &[f64]) {
        struct Hold<'a>(&'a [usize], &'a [f64]);
        impl Visit for Hold<'_> {
            type Out = ();
            fn visit<T: Real>(self, out: &mut [T]) {
                for (&i, &value) in self.0.iter().zip(self.1) {
                    out[i] = T::of(value);
                }
            }
        }
        fine.visit(Hold(&self.hanging.index, values));
    }

    /// P x: the fine edges of the surface from the coarse ones.
    pub fn spread(&self, x: &[f64]) -> Vec<f64> {
        (0..self.hanging.index.len())
            .map(|h| self.hanging.links.row(h).map(|(slot, w)| w * x[slot]).sum())
            .collect()
    }

    /// Pᵀ q: the coarse edges' share of the fine edges' values, by voltage.
    pub fn gather(&self, q: &[f64]) -> Vec<f64> {
        (0..self.surface.index.len())
            .map(|k| self.surface.links.row(k).map(|(h, w)| w * q[h]).sum())
            .collect()
    }

    /// The fine box's response from rest to its surface held at `held`
    /// over a coarse step, in `grid`: the fine part averaged by the
    /// trapezoid, and at the last half step. It reaches a point deeper
    /// each substep, so only that far, and a point more, is stepped.
    pub fn respond(
        &self,
        pool: &odezva_fdtd::pool::Pool,
        local: &Local,
        fine_space: &Space,
        grid: &mut Fields,
        held: &[f64],
    ) -> (Vec<f64>, Vec<f64>) {
        self.hold(grid, held);
        let mut sum = vec![0.0; held.len()];
        let mut pull = vec![0.0; held.len()];
        for (k, (h, e)) in local.shells.iter().enumerate() {
            grid.update_shell(fine_space, h);
            self.pulls(pool, grid, &mut pull);
            let weight = if k + 1 == local.steps { 0.5 } else { 1.0 };
            for (sum, &pull) in sum.iter_mut().zip(&pull) {
                *sum += weight * pull;
            }
            grid.update_shell(fine_space, e);
        }
        let steps = local.steps as f64;
        (sum.iter().map(|sum| sum / steps).collect(), pull)
    }

    /// Steps the coarse grid `steps` fine steps at once: the surface's
    /// system from the fine box's response to its held surface, edge by
    /// edge, edges far enough apart probed together. `fine_space` holds
    /// only the background within the returned depth of its faces.
    pub fn localize(
        &self,
        coarse: &Space,
        fine_space: &Space,
        steps: usize,
    ) -> Result<(Local, String), String> {
        let size = coarse.layout.size();
        let ns = self.surface.index.len();
        let cl = &coarse.lines;
        let fl = &fine_space.lines;
        // How many coarse cells `steps` fine cells span at most, per axis.
        let mut reach = 1;
        for a in 0..3 {
            let cell = |x: f64| cl[a].nodes.partition_point(|&node| node <= x);
            let nodes = &fl[a].nodes;
            for i in 0..nodes.len() {
                let j = (i + steps).min(nodes.len() - 1);
                reach = reach.max(cell(nodes[j]) - cell(nodes[i]) + 1);
            }
        }
        let separation = 2 * (reach + 2) + 1;
        let at = |k: usize| {
            let i = self.surface.index[k];
            ((i / size) % 3, coarse.layout.point(i % size))
        };
        let mut colors: HashMap<(usize, [usize; 3]), Vec<usize>> = HashMap::new();
        for k in 0..ns {
            let (a, p) = at(k);
            colors
                .entry((a, p.map(|c| c % separation)))
                .or_default()
                .push(k);
        }
        let lengths: Vec<f64> = (0..ns)
            .map(|k| {
                let (a, p) = at(k);
                cl[a].h[p[a] - 1]
            })
            .collect();
        // Over the coarse step: G Δt/2M and the step grow by `steps`.
        let (mut factor, mut keep) = (Vec::with_capacity(ns), Vec::with_capacity(ns));
        for k in 0..ns {
            let fine_loss = self.surface.loss[k];
            let loss = steps as f64 * fine_loss;
            factor.push(steps as f64 * self.surface.factor[k] * (1.0 + fine_loss) / (1.0 + loss));
            keep.push((1.0 - loss) / (1.0 + loss));
        }
        let scale: Vec<f64> = (0..ns).map(|k| lengths[k] / factor[k]).collect();
        let local = Local {
            steps,
            shells: (0..steps)
                .map(|k| {
                    (
                        Shell::new(fine_space, Some(false), k + 3),
                        Shell::new(fine_space, Some(true), k + 3),
                    )
                })
                .collect(),
            reached: Shell::new(fine_space, None, steps + 3),
            scale: scale.clone(),
            factor,
            keep,
            system: Rows::default(),
            diagonal: Vec::new(),
        };
        let mut rows: Vec<HashMap<usize, f64>> = vec![HashMap::new(); ns];
        for k in 0..ns {
            rows[k].insert(k, scale[k]);
        }
        let mut trial = Fields::new(fine_space, Precision::Double);
        for probes in colors.values() {
            trial.doubles_mut().fill(0.0);
            let mut unit = vec![0.0; ns];
            for &j in probes {
                unit[j] = 1.0;
            }
            let held = self.spread(&unit);
            let (pulled, _) = self.respond(&coarse.pool, &local, fine_space, &mut trial, &held);
            let gathered = self.gather(&pulled);
            for (i, &g) in gathered.iter().enumerate() {
                if g == 0.0 {
                    continue;
                }
                let (_, pi) = at(i);
                let &j = probes
                    .iter()
                    .min_by_key(|&&j| {
                        let (_, pj) = at(j);
                        (0..3).map(|a| pi[a].abs_diff(pj[a])).max()
                    })
                    .expect("a probe");
                *rows[i].entry(j).or_default() -= 0.5 * lengths[i] * g;
            }
        }
        // K is symmetric but for rounding and the probes' attribution:
        // check, then take its symmetric part.
        let largest = rows
            .iter()
            .flat_map(|row| row.values())
            .fold(0.0f64, |m, v| m.max(v.abs()));
        let mut asymmetry = 0.0f64;
        for i in 0..ns {
            for (&j, &v) in &rows[i] {
                let w = rows[j].get(&i).copied().unwrap_or(0.0);
                asymmetry = asymmetry.max((v - w).abs());
            }
        }
        if asymmetry > 1e-6 * largest {
            return Err(format!(
                "the surface's system is not symmetric ({:.1e} of its largest entry)",
                asymmetry / largest
            ));
        }
        let mut system = Rows::default();
        let mut diagonal = vec![0.0; ns];
        let mut entries = 0;
        for i in 0..ns {
            let mut row: Vec<(usize, f64)> = rows[i]
                .iter()
                .map(|(&j, &v)| (j, 0.5 * (v + rows[j].get(&i).copied().unwrap_or(0.0))))
                .collect();
            row.sort_by_key(|&(j, _)| j);
            diagonal[i] = row.iter().find(|&&(j, _)| j == i).map_or(1.0, |e| e.1);
            entries += row.len();
            system.push(row);
        }
        if diagonal.iter().any(|&d| d <= 0.0) {
            return Err("the surface's system is not positive".into());
        }
        let colors = colors.len();
        let local = Local {
            system,
            diagonal,
            ..local
        };
        Ok((
            local,
            format!(
                "local time steps: {steps} fine steps per coarse step, the surface's system of \
             {ns} edges and {entries} entries from {colors} probes, symmetric to {:.0e}",
                asymmetry / largest
            ),
        ))
    }
}

impl Outer {
    /// Steps the coarse grid `steps` fine steps at once (`Coupling::localize`).
    pub fn localize(&mut self, fine_space: &Space, steps: usize) -> Result<String, String> {
        if self.coupling.stretched() {
            return Err("local time steps do not take a surface in the PML yet".into());
        }
        let (local, note) = self.coupling.localize(&self.space, fine_space, steps)?;
        self.local = Some(local);
        Ok(note)
    }
}

impl Local {
    /// Tasks over the surface's rows: none for few rows.
    fn tasks(pool: &odezva_fdtd::pool::Pool, n: usize) -> usize {
        (n / 256).clamp(1, pool.threads().max(1))
    }

    /// K v.
    pub fn apply(&self, pool: &odezva_fdtd::pool::Pool, v: &[f64], out: &mut [f64]) {
        let n = out.len();
        let tasks = Self::tasks(pool, n);
        let at = Shared(out.as_mut_ptr());
        pool.run(tasks, &|t| {
            for k in t * n / tasks..(t + 1) * n / tasks {
                // SAFETY: each task writes its own stretch of rows.
                unsafe { *at.get().add(k) = self.system.row(k).map(|(j, a)| a * v[j]).sum() };
            }
        });
    }

    /// K x = b by conjugate gradients from `x`, scaled by K's diagonal,
    /// to 10⁻¹² of b. Each iteration takes two passes over the rows: Kz
    /// with p and q = Kp carried on, then x, r and z.
    pub fn solve(&self, pool: &odezva_fdtd::pool::Pool, b: &[f64], x: &mut [f64]) {
        let n = b.len();
        let tasks = Self::tasks(pool, n);
        let mut r = vec![0.0; n];
        self.apply(pool, x, &mut r);
        let mut z = vec![0.0; n];
        let (mut rz, mut rr, mut bb) = (0.0, 0.0, 0.0);
        for k in 0..n {
            r[k] = b[k] - r[k];
            z[k] = r[k] / self.diagonal[k];
            rz += r[k] * z[k];
            rr += r[k] * r[k];
            bb += b[k] * b[k];
        }
        let target = 1e-24 * bb.max(f64::MIN_POSITIVE);
        let (mut p, mut q) = (vec![0.0; n], vec![0.0; n]);
        let mut partial = vec![[0.0f64; 2]; tasks];
        let mut beta = 0.0;
        for _ in 0..200 {
            if rr <= target {
                break;
            }
            let (pp, qp, zp, sums) = (
                Shared(p.as_mut_ptr()),
                Shared(q.as_mut_ptr()),
                Shared(z.as_mut_ptr()),
                Shared(partial.as_mut_ptr()),
            );
            pool.run(tasks, &|t| {
                let mut pq = 0.0;
                // SAFETY: each task writes its own stretch of p, q and its
                // own partial sum, and reads z, which no task writes.
                unsafe {
                    let z = std::slice::from_raw_parts(zp.get(), n);
                    for k in t * n / tasks..(t + 1) * n / tasks {
                        let kz: f64 = self.system.row(k).map(|(j, a)| a * z[j]).sum();
                        let p = &mut *pp.get().add(k);
                        let q = &mut *qp.get().add(k);
                        *p = z[k] + beta * *p;
                        *q = kz + beta * *q;
                        pq += *p * *q;
                    }
                    *sums.get().add(t) = [pq, 0.0];
                }
            });
            let alpha = rz / partial.iter().map(|s| s[0]).sum::<f64>();
            let (xp, rp) = (Shared(x.as_mut_ptr()), Shared(r.as_mut_ptr()));
            let (pr, qr) = (&p, &q);
            let sums = Shared(partial.as_mut_ptr());
            pool.run(tasks, &|t| {
                let (mut rz, mut rr) = (0.0, 0.0);
                // SAFETY: each task writes its own stretch of x, r, z and
                // its own partial sums.
                unsafe {
                    for k in t * n / tasks..(t + 1) * n / tasks {
                        *xp.get().add(k) += alpha * pr[k];
                        let r = &mut *rp.get().add(k);
                        *r -= alpha * qr[k];
                        let z = *r / self.diagonal[k];
                        *zp.get().add(k) = z;
                        rz += *r * z;
                        rr += *r * *r;
                    }
                    *sums.get().add(t) = [rz, rr];
                }
            });
            let next: f64 = partial.iter().map(|s| s[0]).sum();
            rr = partial.iter().map(|s| s[1]).sum();
            beta = next / rz;
            rz = next;
        }
    }
}
