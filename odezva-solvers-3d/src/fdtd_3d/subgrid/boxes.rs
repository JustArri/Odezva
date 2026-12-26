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
    coupling::Coupling,
};

/// A box: its grid, its coupling to its parent and its own boxes.
pub(in super::super) struct Child {
    pub space: Space,
    coupling: Coupling,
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
    children: Vec<ChildRun>,
}

impl Child {
    /// The box on `space` inside `parent`, from parent node `origin` over
    /// `extent` parent cells per axis.
    pub fn new(
        space: Space,
        parent: &Space,
        (origin, extent): ([usize; 3], [usize; 3]),
        materials: (&[[Values; 3]], usize),
        children: Vec<Child>,
    ) -> Result<Self, String> {
        let coupling = Coupling::new(parent, &space, origin, extent, materials)?;
        Ok(Self {
            space,
            coupling,
            children,
        })
    }

    /// A run's fields, each box's general update made by `general`.
    pub fn run(
        &self,
        general: &mut dyn FnMut(&Space) -> Result<General, String>,
    ) -> Result<ChildRun, String> {
        Ok(ChildRun {
            fields: Fields::new(&self.space, Precision::Double),
            general: general(&self.space)?,
            walls: self.space.walls.state(),
            before: vec![0.0; self.coupling.surface.index.len()],
            pull: vec![0.0; self.coupling.hanging.index.len()],
            children: self
                .children
                .iter()
                .map(|child| child.run(general))
                .collect::<Result<_, _>>()?,
        })
    }

    /// After the parent's H step: this box's and its boxes', and the
    /// parent's faces it covers held at 0.
    pub fn step_h(&self, run: &mut ChildRun, parent: &mut Fields) -> Result<(), String> {
        run.fields
            .update_h(&self.space, &mut run.general, &mut run.walls, |_| {})?;
        for (child, child_run) in self.children.iter().zip(&mut run.children) {
            child.step_h(child_run, &mut run.fields)?;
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
        for (child, child_run) in self.children.iter().zip(&mut run.children) {
            child.before_e(child_run, &run.fields);
        }
        run.fields.update_e(&self.space, &mut run.general, |_| {})?;
        for (child, child_run) in self.children.iter().zip(&mut run.children) {
            child.step_e(child_run, &mut run.fields)?;
        }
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

    /// Points per step, this box's and its boxes'.
    pub fn points(&self) -> usize {
        self.space.points() + self.children.iter().map(Child::points).sum::<usize>()
    }
}
