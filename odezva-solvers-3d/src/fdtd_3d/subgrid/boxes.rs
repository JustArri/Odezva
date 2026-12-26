//! Boxes inside the solver's grid: finer grids that hold geometry only,
//! each coupled to its parent as the solver's grid is to the coarse grid
//! around it, the parent on the coarse side. A box may hold boxes.

use super::{
    super::{
        fields::{Fields, Precision},
        general::General,
        medium::Values,
        space::Space,
        walls::WallState,
    },
    coupling::{Coupling, Local},
};

/// A box: its grid, its coupling to its parent and its own boxes.
pub(in super::super) struct Child {
    pub space: Space,
    coupling: Coupling,
    /// With local time steps, its steps per parent step and their parts.
    local: Option<Local>,
    steps: usize,
    pub children: Vec<Child>,
}

/// A box's fields in one run, and its boxes'.
pub(in super::super) struct ChildRun {
    fields: Fields,
    general: General,
    walls: WallState,
    /// The parent's E of the surface before the parent's E step.
    before: Vec<f64>,
    pull: Vec<f64>,
    /// With local time steps, as the coarse grid's run keeps them: the
    /// box's response to a change of its held surface, its faces' part at
    /// the last half step and its running sum, the surface's E as the
    /// parent's faces alone step it, its next E as foreseen and its E a
    /// parent step back.
    response: Option<Fields>,
    last: Vec<f64>,
    sum: Vec<f64>,
    star: Vec<f64>,
    next: Vec<f64>,
    previous: Vec<f64>,
    children: Vec<ChildRun>,
}

impl Child {
    /// The box on `space` inside `parent`, from parent node `origin` over
    /// `extent` parent cells per axis, taking `steps` steps per parent
    /// step.
    pub fn new(
        space: Space,
        parent: &Space,
        (origin, extent): ([usize; 3], [usize; 3]),
        materials: (&[[Values; 3]], usize),
        steps: usize,
        children: Vec<Child>,
    ) -> Result<Self, String> {
        let coupling = Coupling::new(parent, &space, origin, extent, materials)?;
        let local = match steps {
            0 | 1 => None,
            _ => Some(coupling.localize(parent, &space, steps)?.0),
        };
        Ok(Self {
            space,
            coupling,
            local,
            steps: steps.max(1),
            children,
        })
    }

    /// A run's fields, each box's general update made by `general`.
    pub fn run(
        &self,
        general: &mut dyn FnMut(&Space) -> Result<General, String>,
    ) -> Result<ChildRun, String> {
        let (ns, nh) = (
            self.coupling.surface.index.len(),
            self.coupling.hanging.index.len(),
        );
        Ok(ChildRun {
            fields: Fields::new(&self.space, Precision::Double),
            general: general(&self.space)?,
            walls: self.space.walls.state(),
            before: vec![0.0; ns],
            pull: vec![0.0; nh],
            response: self
                .local
                .as_ref()
                .map(|_| Fields::new(&self.space, Precision::Double)),
            last: vec![0.0; nh],
            sum: vec![0.0; nh],
            star: vec![0.0; ns],
            next: vec![0.0; ns],
            previous: vec![0.0; ns],
            children: self
                .children
                .iter()
                .map(|child| child.run(general))
                .collect::<Result<_, _>>()?,
        })
    }

    /// After the parent's H step: this box's and its boxes', and the
    /// parent's faces it covers held at 0.
    /// With local time steps the box steps in `step_e`.
    pub fn step_h(&self, run: &mut ChildRun, parent: &mut Fields) -> Result<(), String> {
        if self.local.is_none() {
            self.own_h(run)?;
        }
        for &i in &self.coupling.covered_h {
            parent.set(i, 0.0);
        }
        Ok(())
    }

    /// Before the parent's E step: its E of the surface.
    pub fn before_e(&self, run: &mut ChildRun, parent: &Fields) {
        for (before, &i) in run.before.iter_mut().zip(&self.coupling.surface.index) {
            *before = parent.get(i);
        }
    }

    /// After the parent's E step: this box's E and its boxes', then the
    /// parent's E of the surface from its faces outside and the box's
    /// inside, the parent's covered E held at 0, and the box's hanging E
    /// from the parent's surface.
    pub fn step_e(&self, run: &mut ChildRun, parent: &mut Fields) -> Result<(), String> {
        if let Some(local) = &self.local {
            return self.local_e(local, run, parent);
        }
        self.own_e(run)?;
        let Coupling {
            covered_e,
            surface,
            hanging,
            ..
        } = &self.coupling;
        for (k, pull) in run.pull.iter_mut().enumerate() {
            *pull = hanging
                .faces
                .row(k)
                .map(|(i, d)| d * run.fields.get(i))
                .sum();
        }
        for k in 0..surface.index.len() {
            let outside: f64 = surface.faces.row(k).map(|(i, d)| d * parent.get(i)).sum();
            let inside: f64 = surface.links.row(k).map(|(h, w)| w * run.pull[h]).sum();
            let value = surface.keep[k] * run.before[k] + surface.factor[k] * (outside + inside);
            parent.set(surface.index[k], value);
        }
        for &i in covered_e {
            parent.set(i, 0.0);
        }
        for (k, &i) in hanging.index.iter().enumerate() {
            let value: f64 = hanging
                .links
                .row(k)
                .map(|(slot, w)| w * parent.get(surface.index[slot]))
                .sum();
            run.fields.set(i, value);
        }
        Ok(())
    }

    /// The box's H step and its boxes'.
    fn own_h(&self, run: &mut ChildRun) -> Result<(), String> {
        run.fields
            .update_h(&self.space, &mut run.general, &mut run.walls, |_| {})?;
        for (child, child_run) in self.children.iter().zip(&mut run.children) {
            child.step_h(child_run, &mut run.fields)?;
        }
        Ok(())
    }

    /// The box's E step and its boxes'.
    fn own_e(&self, run: &mut ChildRun) -> Result<(), String> {
        for (child, child_run) in self.children.iter().zip(&mut run.children) {
            child.before_e(child_run, &run.fields);
        }
        run.fields.update_e(&self.space, &mut run.general, |_| {})?;
        for (child, child_run) in self.children.iter().zip(&mut run.children) {
            child.step_e(child_run, &mut run.fields)?;
        }
        Ok(())
    }

    /// After the parent's E step, with local time steps, as the coarse
    /// grid steps around the solver's grid: the surface's E as the parent's
    /// faces alone step it, the box's steps with its surface held at the
    /// mean of its E now and next as foreseen, then the surface's next E
    /// solved for, the box's response to the difference added to it, and
    /// the parent's E of the surface from its faces and the box's part
    /// averaged over the step.
    fn local_e(
        &self,
        local: &Local,
        run: &mut ChildRun,
        parent: &mut Fields,
    ) -> Result<(), String> {
        let Coupling {
            covered_e, surface, ..
        } = &self.coupling;
        let pool = &self.space.pool;
        for k in 0..surface.index.len() {
            let outside: f64 = surface.faces.row(k).map(|(i, d)| d * parent.get(i)).sum();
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
        self.coupling
            .hold(&mut run.fields, &self.coupling.spread(&mean));
        for (sum, &last) in run.sum.iter_mut().zip(&run.last) {
            *sum = 0.5 * last;
        }
        for _ in 0..self.steps {
            self.own_h(run)?;
            self.coupling.pulls(pool, &mut run.fields, &mut run.pull);
            for (sum, &pull) in run.sum.iter_mut().zip(&run.pull) {
                *sum += pull;
            }
            self.own_e(run)?;
        }
        let steps = self.steps as f64;
        let ns = surface.index.len();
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
        let foreseen = run.next.clone();
        let mut kx = vec![0.0; ns];
        local.apply(pool, &foreseen, &mut kx);
        let rhs: Vec<f64> = (0..ns)
            .map(|k| {
                let x = run.star[k] + local.factor[k] * gathered[k] - foreseen[k];
                local.scale[k] * x + kx[k]
            })
            .collect();
        let mut x = foreseen.clone();
        local.solve(pool, &rhs, &mut x);
        let change: Vec<f64> = x
            .iter()
            .zip(&foreseen)
            .map(|(x, f)| 0.5 * (x - f))
            .collect();
        let mut response = run.response.take().expect("a response grid");
        let (pulled, last) = self.coupling.respond(
            pool,
            local,
            &self.space,
            &mut response,
            &self.coupling.spread(&change),
        );
        response.drain_shell(&mut run.fields, &self.space, &local.reached);
        run.response = Some(response);
        for k in 0..averaged.len() {
            averaged[k] += pulled[k];
            run.last[k] += last[k];
        }
        let gathered = self.coupling.gather(&averaged);
        for (k, &i) in surface.index.iter().enumerate() {
            parent.set(i, run.star[k] + local.factor[k] * gathered[k]);
        }
        for &i in covered_e {
            parent.set(i, 0.0);
        }
        Ok(())
    }

    /// The energy this box and its boxes hold.
    pub fn energy(&self, run: &ChildRun) -> f64 {
        run.fields.energy(&self.space, &run.general)
            + self
                .children
                .iter()
                .zip(&run.children)
                .map(|(child, run)| child.energy(run))
                .sum::<f64>()
    }

    /// How many boxes: this one and those inside it.
    pub fn count(&self) -> usize {
        1 + self.children.iter().map(Child::count).sum::<usize>()
    }

    /// The most steps per parent step it or a box inside it takes, per
    /// level, its own first.
    pub fn steps(&self) -> Vec<usize> {
        let mut steps = vec![self.steps];
        for child in &self.children {
            for (k, n) in child.steps().into_iter().enumerate() {
                match steps.get_mut(k + 1) {
                    Some(most) => *most = (*most).max(n),
                    None => steps.push(n),
                }
            }
        }
        steps
    }

    /// How deep its boxes nest, itself one level.
    pub fn depth(&self) -> usize {
        1 + self.children.iter().map(Child::depth).max().unwrap_or(0)
    }

    /// Points per step, this box's and its boxes'.
    pub fn points(&self) -> usize {
        self.space.points() + self.children.iter().map(Child::points).sum::<usize>()
    }
}
