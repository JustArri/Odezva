//! The modes of a port: eigenmodes of the grid's own plane across it.
//!
//! On a node plane normal to n, with tangent axes (u, v, n) right-handed,
//! a wave e^{−jβn} turns the grid's curls into an eigenproblem for the
//! tangential E alone: Gauss's law, D'·(εE) = 0, gives E_n, and
//!
//! - κ² E_u = ω̃² μ_v ε_u E_u − μ_v D'_v (μ_n⁻¹ C E) + D_u g,
//! - κ² E_v = ω̃² μ_u ε_v E_v + μ_u D'_u (μ_n⁻¹ C E) + D_v g,
//!
//! with C E = D_u E_v − D_v E_u (what H_n circulates), g = ε_n⁻¹ D'·(εE),
//! D the differences onto cells, D' those onto nodes, ω̃ =
//! (2/Δt) sin(ωΔt/2) and κ = (2/Δn) sin(βΔn/2) the grid's frequency and
//! normal wavenumber. The tangential H follows without the normal fields:
//! h = n̂ × (K E)/(ω̃κ), K = ω̃²ε − Cᵀ μ_n⁻¹ C, so a mode carries
//! Eᵀ W K E/(2ω̃κ) through the plane, W the points' areas. A mode of the
//! discrete plane is an exact mode of the discrete guide.
//!
//! The matrix is real and, unless the plane is one material, not
//! symmetric; for lossless planes its eigenvalues are real. The largest κ²
//! are those nearest a shift just above ω̃² max(εμ), which
//! [`eigen::nearest`] finds.

use super::eigen::{self, Sparse};

/// How the plane ends on one side of a tangent axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Closure {
    /// Tangential E held at 0: the grid's electric face, or a wall the
    /// port puts at its edge.
    Electric,
    /// Tangential H held at 0.
    Magnetic,
    /// The axis wraps around.
    Periodic,
}

/// A port's plane, as the grid gives it: lengths and media of its points.
/// Points along a tangent axis are its nodes and cells; on a periodic
/// axis the last node is the first, so nodes and cells are as many.
#[derive(Debug, Clone)]
pub(super) struct Section {
    pub nodes: [usize; 2],
    pub cells: [usize; 2],
    pub closure: [[Closure; 2]; 2],
    /// Per axis: 1 / the dual length at each node, and that length, m.
    pub node_inverse: [Vec<f64>; 2],
    pub node_length: [Vec<f64>; 2],
    /// Per axis: 1 / each cell's length, and that length, m.
    pub cell_inverse: [Vec<f64>; 2],
    pub cell_length: [Vec<f64>; 2],
    /// Per tangential E: E_u at (cell a, node b), index a + cells[0] b;
    /// E_v at (node a, cell b), index a + nodes[0] b. Its ε (absolute),
    /// the μ of the tangential H across it (μ_v at E_u, μ_u at E_v), and
    /// whether it is held at 0.
    pub eps: [Vec<f64>; 2],
    pub mu: [Vec<f64>; 2],
    pub held: [Vec<bool>; 2],
    /// 1/ε_n at each node, a + nodes[0] b; 0 where E_n is held.
    pub inverse_eps_n: Vec<f64>,
    /// 1/μ_n at each cell, a + cells[0] b.
    pub inverse_mu_n: Vec<f64>,
    /// Faces that borrow area from their neighbors (the conductors'
    /// enlarged cells, see [`super::walls`]): per tangential E, the points
    /// whose H across it the H across this one borrows from, the share of
    /// their circulation it takes over its own area and the share β of
    /// their area; per cell, alike for H_n. Empty where none does. A face
    /// borrows only from faces that do not. A lender's H keeps its update,
    /// but its E see β of the borrower's H in place of as much of its own.
    pub borrow: [Vec<Vec<(usize, f64, f64)>>; 2],
    pub borrow_n: Vec<Vec<(usize, f64, f64)>>,
}

/// A mode of the plane at one frequency.
#[derive(Debug, Clone)]
pub(super) struct PlaneMode {
    /// rad²/m².
    pub kappa2: f64,
    /// Per free unknown of the [`Operator`], Σ W u² = 1, its largest value
    /// positive.
    pub u: Vec<f64>,
}

/// One unknown of the operator: E_u (0) or E_v (1) and its point's index
/// in [`Section::eps`] and alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Unknown {
    pub component: usize,
    pub a: usize,
    pub b: usize,
    pub point: usize,
}

const FREE: usize = usize::MAX;

/// A lender's row, the share it lends in all, and its borrowers' rows
/// with their shares.
type Restore = (usize, f64, Vec<(usize, f64)>);

/// The plane's matrix, without its frequency.
#[derive(Debug, Clone, Default)]
pub(super) struct Operator {
    pub unknowns: Vec<Unknown>,
    /// K without ω̃² ε: −Cᵀ μ_n⁻¹ C.
    curl: Sparse,
    /// A without ω̃² μ ε: Q⁻¹ curl + D g, Q⁻¹ diag(μ) but where faces
    /// borrow.
    stiff: Sparse,
    /// Per unknown: μ ε, ε and W; and Q⁻¹ ε off its diagonal.
    mass: Vec<f64>,
    lent: Sparse,
    /// Per lending unknown: its row, the share it lends in all, and the
    /// borrowers' rows with their shares: its H from K E's.
    restore: Vec<Restore>,
    pub eps: Vec<f64>,
    pub area: Vec<f64>,
}

type Form = Vec<(usize, f64)>;

impl Section {
    /// A plane of these points with no media yet.
    pub fn empty(nodes: [usize; 2], cells: [usize; 2], closure: [[Closure; 2]; 2]) -> Self {
        Self {
            nodes,
            cells,
            closure,
            node_inverse: Default::default(),
            node_length: Default::default(),
            cell_inverse: Default::default(),
            cell_length: Default::default(),
            eps: Default::default(),
            mu: Default::default(),
            held: Default::default(),
            inverse_eps_n: Vec::new(),
            inverse_mu_n: Vec::new(),
            borrow: Default::default(),
            borrow_n: Vec::new(),
        }
    }

    fn wrap(&self, axis: usize, i: isize, count: usize) -> Option<usize> {
        if self.closure[axis][0] == Closure::Periodic {
            Some(i.rem_euclid(count as isize) as usize)
        } else {
            (0..count as isize).contains(&i).then_some(i as usize)
        }
    }

    fn node(&self, axis: usize, i: isize) -> Option<usize> {
        self.wrap(axis, i, self.nodes[axis])
    }

    fn cell(&self, axis: usize, i: isize) -> Option<usize> {
        self.wrap(axis, i, self.cells[axis])
    }

    /// The point index of E_u at (cell a, node b) or of E_v at (node a,
    /// cell b).
    fn point(&self, component: usize, a: usize, b: usize) -> usize {
        match component {
            0 => a + self.cells[0] * b,
            _ => a + self.nodes[0] * b,
        }
    }

    /// The points of each component: (along u, along v).
    fn extent(&self, component: usize) -> (usize, usize) {
        match component {
            0 => (self.cells[0], self.nodes[1]),
            _ => (self.nodes[0], self.cells[1]),
        }
    }
}

impl Operator {
    pub fn new(section: &Section) -> Self {
        // Rows along the longer axis, each a row of the shorter one, so the
        // band is about two rows wide; a periodic axis folds its rows in
        // from both ends to keep its wrap in the band.
        let major = usize::from(section.nodes[1] >= section.nodes[0]);
        let folded = section.closure[major][0] == Closure::Periodic;
        let rows = section.nodes[major];
        let fold = |r: usize| {
            if !folded {
                r
            } else if 2 * r < rows {
                2 * r
            } else {
                2 * (rows - 1 - r) + 1
            }
        };
        let mut unknowns = Vec::new();
        for component in 0..2 {
            let (nu, nv) = section.extent(component);
            for b in 0..nv {
                for a in 0..nu {
                    let point = section.point(component, a, b);
                    if section.held[component][point] {
                        continue;
                    }
                    unknowns.push(Unknown {
                        component,
                        a,
                        b,
                        point,
                    });
                }
            }
        }
        let key = |unknown: &Unknown| {
            let (row, minor) = if major == 1 {
                (unknown.b, unknown.a)
            } else {
                (unknown.a, unknown.b)
            };
            // E_u's rows and E_v's alternate along the major axis: on v,
            // E_u's node row b then E_v's cell row b; on u, E_v's node row
            // a then E_u's cell row a.
            let first = if major == 1 {
                unknown.component
            } else {
                1 - unknown.component
            };
            (fold(row), first, minor)
        };
        unknowns.sort_by_key(key);
        let mut index = [
            vec![FREE; section.eps[0].len()],
            vec![FREE; section.eps[1].len()],
        ];
        for (k, unknown) in unknowns.iter().enumerate() {
            index[unknown.component][unknown.point] = k;
        }
        let n = unknowns.len();
        let e = |component: usize, a: Option<usize>, b: Option<usize>| -> Option<usize> {
            let (a, b) = (a?, b?);
            let k = index[component][section.point(component, a, b)];
            (k != FREE).then_some(k)
        };
        // g at node (a, b): ε_n⁻¹ D'·(εE). Past a magnetic end normal E
        // mirrors oddly, so the node's half dual cell takes its one cell's
        // E alone, which is (E − (−E))/Δ; an electric end's g is 0.
        let g = |a: usize, b: usize| -> Form {
            let mut form = Form::new();
            let inverse = section.inverse_eps_n[a + section.nodes[0] * b];
            if inverse == 0.0 {
                return form;
            }
            let (ai, bi) = (a as isize, b as isize);
            let factor = inverse * section.node_inverse[0][a];
            for (cell, sign) in [(section.cell(0, ai), 1.0), (section.cell(0, ai - 1), -1.0)] {
                if let Some(cell) = cell
                    && let Some(k) = e(0, Some(cell), Some(b))
                {
                    let eps = section.eps[0][section.point(0, cell, b)];
                    form.push((k, sign * factor * eps));
                }
            }
            let factor = inverse * section.node_inverse[1][b];
            for (cell, sign) in [(section.cell(1, bi), 1.0), (section.cell(1, bi - 1), -1.0)] {
                if let Some(cell) = cell
                    && let Some(k) = e(1, Some(a), Some(cell))
                {
                    let eps = section.eps[1][section.point(1, a, cell)];
                    form.push((k, sign * factor * eps));
                }
            }
            form
        };
        // C E at cell (a, b), times `factor`.
        let c = |form: &mut Form, a: usize, b: usize, factor: f64| {
            let (ai, bi) = (a as isize, b as isize);
            let du = factor * section.cell_inverse[0][a];
            let dv = factor * section.cell_inverse[1][b];
            for (k, value) in [
                (e(1, section.node(0, ai + 1), Some(b)), du),
                (e(1, Some(a), Some(b)), -du),
                (e(0, Some(a), section.node(1, bi + 1)), -dv),
                (e(0, Some(a), Some(b)), dv),
            ] {
                if let Some(k) = k {
                    form.push((k, value));
                }
            }
        };
        // X = μ_n⁻¹ C E at cell (a, b), with what it borrows.
        let x = |a: usize, b: usize| -> Form {
            let mut form = Form::new();
            let cell = a + section.cells[0] * b;
            let inverse = section.inverse_mu_n[cell];
            c(&mut form, a, b, inverse);
            for &(other, share, _) in section.borrow_n.get(cell).map_or(&[][..], |list| &list[..]) {
                c(
                    &mut form,
                    other % section.cells[0],
                    other / section.cells[0],
                    inverse * share,
                );
            }
            form
        };
        let add = |form: &mut Form, other: Form, factor: f64| {
            form.extend(other.into_iter().map(|(k, v)| (k, v * factor)));
        };
        // The lenders, by cell and by tangential E, with each borrower and
        // its β.
        let mut lenders_n: Vec<Vec<(usize, f64)>> = vec![Vec::new(); section.borrow_n.len()];
        for (cell, list) in section.borrow_n.iter().enumerate() {
            for &(other, _, beta) in list {
                lenders_n[other].push((cell, beta));
            }
        }
        let lenders: [Vec<Vec<(usize, f64, f64)>>; 2] = std::array::from_fn(|component| {
            let mut lenders = vec![Vec::new(); section.borrow[component].len()];
            for (point, list) in section.borrow[component].iter().enumerate() {
                for &(other, share, beta) in list {
                    lenders[other].push((point, beta, share));
                }
            }
            lenders
        });
        // H_n as the E around a cell see it: a lender's own less what it
        // lent, and that share of its borrowers'.
        let seen = |a: usize, b: usize| -> Form {
            let cell = a + section.cells[0] * b;
            let lent = lenders_n.get(cell).map_or(&[][..], |list| &list[..]);
            if lent.is_empty() {
                return x(a, b);
            }
            let total: f64 = lent.iter().map(|&(_, beta)| beta).sum();
            let mut form = Form::new();
            add(&mut form, x(a, b), 1.0 - total);
            for &(other, beta) in lent {
                add(
                    &mut form,
                    x(other % section.cells[0], other / section.cells[0]),
                    beta,
                );
            }
            form
        };
        // The curl a tangential E's row takes, whether or not it is an
        // unknown: −D'_v X at node b for E_u, +D'_u X at node a for E_v.
        let curl_of = |component: usize, a: usize, b: usize| -> Form {
            let (ai, bi) = (a as isize, b as isize);
            let mut form = Form::new();
            if component == 0 {
                let inverse = section.node_inverse[1][b];
                if let Some(cell) = section.cell(1, bi) {
                    add(&mut form, seen(a, cell), -inverse);
                }
                if let Some(cell) = section.cell(1, bi - 1) {
                    add(&mut form, seen(a, cell), inverse);
                }
            } else {
                let inverse = section.node_inverse[0][a];
                if let Some(cell) = section.cell(0, ai) {
                    add(&mut form, seen(cell, b), inverse);
                }
                if let Some(cell) = section.cell(0, ai - 1) {
                    add(&mut form, seen(cell, b), -inverse);
                }
            }
            form
        };
        let mut curl = Sparse::new(n);
        let mut stiff = Sparse::new(n);
        let mut lent = Sparse::new(n);
        let mut mass = vec![0.0; n];
        let mut eps = vec![0.0; n];
        let mut area = vec![0.0; n];
        for (row, unknown) in unknowns.iter().enumerate() {
            let (a, b) = (unknown.a, unknown.b);
            let (ai, bi) = (a as isize, b as isize);
            let curl_form = curl_of(unknown.component, a, b);
            let mut gradient = Form::new();
            if unknown.component == 0 {
                // D_u g across cell a.
                let du = section.cell_inverse[0][a];
                if let Some(node) = section.node(0, ai + 1) {
                    add(&mut gradient, g(node, b), du);
                }
                add(&mut gradient, g(a, b), -du);
                area[row] = section.cell_length[0][a] * section.node_length[1][b];
            } else {
                // D_v g across cell b.
                let dv = section.cell_inverse[1][b];
                if let Some(node) = section.node(1, bi + 1) {
                    add(&mut gradient, g(a, node), dv);
                }
                add(&mut gradient, g(a, b), -dv);
                area[row] = section.node_length[0][a] * section.cell_length[1][b];
            }
            // κ² E = Q⁻¹ (ω̃² ε E + curl) + D g, Q mapping the plain
            // curls of the H across the plane's E to that H as the E see
            // it: Q = Pᵀ M⁻¹ P A, P what faces lend and borrow, M their
            // masses μA, A their areas; Q⁻¹ = diag(μ) but where faces do.
            let (c, p) = (unknown.component, unknown.point);
            let mu = |j: usize| section.mu[c][j];
            let mut q: Vec<(usize, f64)> = Vec::new();
            let borrowed = section.borrow[c].get(p).map_or(&[][..], |list| &list[..]);
            let lending = lenders[c].get(p).map_or(&[][..], |list| &list[..]);
            if !borrowed.is_empty() {
                let mut own = mu(p);
                for &(lender, share, beta) in borrowed {
                    let ratio = share / beta;
                    let lent: f64 = lenders[c][lender].iter().map(|&(_, beta, _)| beta).sum();
                    let held = mu(lender) / (1.0 - lent);
                    own += beta * beta * ratio * held;
                    q.push((lender, -beta * ratio * held));
                    for &(other, other_beta, _) in &lenders[c][lender] {
                        if other != p {
                            q.push((other, beta * other_beta * ratio * held));
                        }
                    }
                }
                q.push((p, own));
            } else if !lending.is_empty() {
                let lent: f64 = lending.iter().map(|&(_, beta, _)| beta).sum();
                let held = mu(p) / (1.0 - lent);
                q.push((p, held));
                for &(other, beta, _) in lending {
                    q.push((other, -beta * held));
                }
            } else {
                q.push((p, mu(p)));
            }
            eps[row] = section.eps[c][p];
            for &(k, value) in &curl_form {
                curl.add(row, k, value);
            }
            let nu = section.extent(c).0;
            for &(j, factor) in &q {
                let (ja, jb) = (j % nu, j / nu);
                let form = if j == p {
                    curl_form.clone()
                } else {
                    curl_of(c, ja, jb)
                };
                for (k, value) in form {
                    stiff.add(row, k, factor * value);
                }
                if j == p {
                    mass[row] = factor * eps[row];
                } else if let Some(k) = e(c, Some(ja), Some(jb)) {
                    lent.add(row, k, factor * section.eps[c][j]);
                }
            }
            for (k, value) in gradient {
                stiff.add(row, k, value);
            }
        }
        // K E gives the H across each E as the E see it; a lender's own
        // takes its borrowers' back out.
        let mut restore = Vec::new();
        for (row, unknown) in unknowns.iter().enumerate() {
            let lending = &lenders[unknown.component];
            let Some(list) = lending.get(unknown.point).filter(|list| !list.is_empty()) else {
                continue;
            };
            let lent: f64 = list.iter().map(|&(_, beta, _)| beta).sum();
            let rows = list
                .iter()
                .filter_map(|&(other, beta, _)| {
                    let k = index[unknown.component][other];
                    (k != FREE).then_some((k, beta))
                })
                .collect();
            restore.push((row, lent, rows));
        }
        curl.compress();
        stiff.compress();
        lent.compress();
        Self {
            unknowns,
            curl,
            stiff,
            mass,
            lent,
            restore,
            eps,
            area,
        }
    }

    pub fn len(&self) -> usize {
        self.unknowns.len()
    }

    /// The `count` modes of largest κ² at ω̃², largest first.
    pub fn modes(&self, omega2: f64, count: usize) -> Vec<PlaneMode> {
        let n = self.len();
        if n == 0 {
            return Vec::new();
        }
        let top = self.mass.iter().fold(0.0f64, |a, &m| a.max(m)) * omega2;
        let mut matrix = self.stiff.clone();
        for (k, &mass) in self.mass.iter().enumerate() {
            matrix.add(k, k, omega2 * mass);
        }
        for (k, row) in self.lent.rows.iter().enumerate() {
            for &(column, value) in row {
                matrix.add(k, column, omega2 * value);
            }
        }
        matrix.compress();
        let mut modes: Vec<PlaneMode> = eigen::nearest(&matrix, top * (1.0 + 1e-3), count)
            .into_iter()
            .map(|pair| {
                let mut u = pair.vector;
                let size: f64 = u
                    .iter()
                    .zip(&self.area)
                    .map(|(u, w)| w * u * u)
                    .sum::<f64>()
                    .sqrt();
                let peak = u
                    .iter()
                    .copied()
                    .fold(0.0, |a: f64, b: f64| if b.abs() > a.abs() { b } else { a });
                let size = if peak < 0.0 { -size } else { size };
                for value in &mut u {
                    *value /= size;
                }
                PlaneMode {
                    kappa2: pair.value,
                    u,
                }
            })
            .collect();
        modes.sort_by(|a, b| b.kappa2.total_cmp(&a.kappa2));
        modes
    }

    /// K u: what the mode's tangential H is made of.
    pub fn k_times(&self, omega2: f64, u: &[f64]) -> Vec<f64> {
        let mut out = vec![0.0; u.len()];
        self.curl.apply(u, &mut out);
        for ((out, &eps), &u) in out.iter_mut().zip(&self.eps).zip(u) {
            *out += omega2 * eps * u;
        }
        let seen = out.clone();
        for (row, lent, rows) in &self.restore {
            let taken: f64 = rows.iter().map(|&(k, beta)| beta * seen[k]).sum();
            out[*row] = (seen[*row] - taken) / (1.0 - lent);
        }
        out
    }

    /// Σ W u v.
    pub fn product(&self, u: &[f64], v: &[f64]) -> f64 {
        u.iter()
            .zip(v)
            .zip(&self.area)
            .map(|((u, v), w)| w * u * v)
            .sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    const EPS_0: f64 = 8.854_187_812_8e-12;
    const MU_0: f64 = 1.256_637_062_12e-6;
    const C_0: f64 = 299_792_458.0;

    /// A uniform plane of `nu` × `nv` cells of `h`, closed by `closure` on
    /// both axes, filled by `eps_r` at each E_u, E_v and E_n point
    /// position (x, y), m.
    fn plane(
        cells: [usize; 2],
        h: f64,
        closure: Closure,
        eps_r: impl Fn(f64, f64) -> f64,
    ) -> Section {
        let periodic = closure == Closure::Periodic;
        let nodes = cells.map(|c| if periodic { c } else { c + 1 });
        let node_length = |axis: usize| -> Vec<f64> {
            (0..nodes[axis])
                .map(|i| {
                    if !periodic && (i == 0 || i == nodes[axis] - 1) {
                        h / 2.0
                    } else {
                        h
                    }
                })
                .collect()
        };
        let node_length = [node_length(0), node_length(1)];
        let wall = |axis: usize, i: usize| !periodic && (i == 0 || i == nodes[axis] - 1);
        let eu = |a: usize, b: usize| ((a as f64 + 0.5) * h, b as f64 * h);
        let ev = |a: usize, b: usize| (a as f64 * h, (b as f64 + 0.5) * h);
        let mut eps = [Vec::new(), Vec::new()];
        let mut held = [Vec::new(), Vec::new()];
        for b in 0..nodes[1] {
            for a in 0..cells[0] {
                let (x, y) = eu(a, b);
                eps[0].push(eps_r(x, y) * EPS_0);
                held[0].push(wall(1, b));
            }
        }
        for b in 0..cells[1] {
            for a in 0..nodes[0] {
                let (x, y) = ev(a, b);
                eps[1].push(eps_r(x, y) * EPS_0);
                held[1].push(wall(0, a));
            }
        }
        let mut inverse_eps_n = Vec::new();
        for b in 0..nodes[1] {
            for a in 0..nodes[0] {
                inverse_eps_n.push(if wall(0, a) || wall(1, b) {
                    0.0
                } else {
                    1.0 / (eps_r(a as f64 * h, b as f64 * h) * EPS_0)
                });
            }
        }
        Section {
            nodes,
            cells,
            closure: [[closure; 2]; 2],
            node_inverse: node_length
                .clone()
                .map(|l| l.iter().map(|l| 1.0 / l).collect()),
            node_length,
            cell_inverse: cells.map(|c| vec![1.0 / h; c]),
            cell_length: cells.map(|c| vec![h; c]),
            mu: [vec![MU_0; eps[0].len()], vec![MU_0; eps[1].len()]],
            eps,
            held,
            inverse_eps_n,
            inverse_mu_n: vec![1.0 / MU_0; cells[0] * cells[1]],
            borrow: Default::default(),
            borrow_n: Vec::new(),
        }
    }

    #[test]
    fn a_rectangular_guide_has_the_discrete_closed_form_modes() {
        // a = 2b: TE₂₀ and TE₀₁ are degenerate, as are TE₁₁ and TM₁₁.
        let (h, cells) = (1e-3, [20, 10]);
        let section = plane(cells, h, Closure::Electric, |_, _| 1.0);
        let operator = Operator::new(&section);
        let f = 25e9;
        let omega2 = (2.0 * PI * f).powi(2);
        let k = |m: usize, cells: usize| (2.0 / h) * (m as f64 * PI / (2.0 * cells as f64)).sin();
        let kappa2 = |m: usize, n: usize| {
            omega2 / (C_0 * C_0) - k(m, cells[0]).powi(2) - k(n, cells[1]).powi(2)
        };
        let expected = [
            kappa2(1, 0),
            kappa2(2, 0),
            kappa2(0, 1),
            kappa2(1, 1),
            kappa2(1, 1),
        ];
        let modes = operator.modes(omega2, 5);
        let found: Vec<f64> = modes.iter().map(|mode| mode.kappa2).collect();
        let scale = omega2 / (C_0 * C_0);
        for (found, expected) in found.iter().zip(expected) {
            assert!(
                (found - expected).abs() < 1e-9 * scale,
                "{found:?} against {expected:?}"
            );
        }
        // TE₁₀'s E is E_v alone, sin(πx/a).
        let te10 = &modes[0];
        for (unknown, &u) in operator.unknowns.iter().zip(&te10.u) {
            if unknown.component == 0 {
                assert!(u.abs() < 1e-8, "{u}");
            }
        }
        // Its power is positive; h is n̂ × K u/(ω̃κ).
        let ku = operator.k_times(omega2, &te10.u);
        assert!(operator.product(&te10.u, &ku) > 0.0);
    }

    #[test]
    fn a_partly_filled_guide_matches_its_transverse_resonance() {
        // A guide 20 × 10 mm, εr 4 below x = 5 mm, TE₁₀-like LSE mode:
        // k₁ tan(k₂ (a − d)) = −k₂ tan(k₁ d), kᵢ² = εᵢ k₀² − κ².
        let (h, cells) = (0.25e-3, [80, 4]);
        let (a, d) = (0.02, 0.005);
        let section = plane(cells, h, Closure::Electric, |x, _| {
            if x < d - 1e-12 {
                4.0
            } else if (x - d).abs() < 1e-12 {
                2.5
            } else {
                1.0
            }
        });
        let operator = Operator::new(&section);
        let f = 10e9;
        let k0 = 2.0 * PI * f / C_0;
        let mode = &operator.modes(k0 * k0 * C_0 * C_0, 1)[0];
        // E_v = sin(k₁x) in the fill, ∝ sin(k₂(a − x)) beyond; without
        // poles: sin(k₁d) cos(k₂L) + k₁ cos(k₁d) sin(k₂L)/k₂ = 0, with
        // sin and cos hyperbolic where k₂ is imaginary.
        let length = a - d;
        let relation = |kappa2: f64| {
            let k1 = (4.0 * k0 * k0 - kappa2).sqrt();
            let k2 = k0 * k0 - kappa2;
            let (sine, cosine) = if k2 > 0.0 {
                let k2 = k2.sqrt();
                ((k2 * length).sin() / k2, (k2 * length).cos())
            } else if k2 < 0.0 {
                let gamma = (-k2).sqrt();
                ((gamma * length).sinh() / gamma, (gamma * length).cosh())
            } else {
                (length, 1.0)
            };
            (k1 * d).sin() * cosine + k1 * (k1 * d).cos() * sine
        };
        // The largest root: scan down from the filled guide's κ².
        let full = 4.0 * k0 * k0 - 1.0;
        let steps = 20_000;
        let at = |k: usize| full * (1.0 - k as f64 / steps as f64);
        let k = (1..steps)
            .find(|&k| relation(at(k)).signum() != relation(at(k - 1)).signum())
            .expect("a root");
        let (mut low, mut high) = (at(k), at(k - 1));
        let low_sign = relation(low).signum();
        for _ in 0..200 {
            let middle = 0.5 * (low + high);
            if relation(middle).signum() == low_sign {
                low = middle;
            } else {
                high = middle;
            }
        }
        let n_eff = mode.kappa2.sqrt() / k0;
        let exact = low.sqrt() / k0;
        assert!((n_eff - exact).abs() < 2e-3, "{n_eff} against {exact}");
    }

    #[test]
    fn a_periodic_cell_has_two_plane_waves_at_the_top() {
        let (h, cells) = (1e-3, [12, 12]);
        let section = plane(cells, h, Closure::Periodic, |_, _| 2.0);
        let operator = Operator::new(&section);
        let omega2 = (2.0 * PI * 10e9).powi(2);
        let modes = operator.modes(omega2, 3);
        let top = 2.0 * omega2 / (C_0 * C_0);
        assert!((modes[0].kappa2 - top).abs() < 1e-9 * top);
        assert!((modes[1].kappa2 - top).abs() < 1e-9 * top);
        assert!(modes[2].kappa2 < top * (1.0 - 1e-3));
        let cross = operator.product(&modes[0].u, &modes[1].u);
        assert!(cross.abs() < 0.99, "{cross}");
    }
}
