//! What the experiment meshes: boxes, cylinders and spheres of perfect
//! conductor or dielectric in a box with perfectly conducting walls.

#[derive(Debug, Clone, Copy)]
pub enum Shape {
    Box {
        min: [f64; 3],
        max: [f64; 3],
    },
    /// Along `axis`, its center at `center` in the other two axes, in
    /// order (y, z for x; z, x for y; x, y for z).
    Cylinder {
        axis: usize,
        center: [f64; 2],
        radius: f64,
        range: (f64, f64),
    },
    Sphere {
        center: [f64; 3],
        radius: f64,
    },
}

impl Shape {
    pub fn contains(&self, p: [f64; 3]) -> bool {
        match *self {
            Shape::Box { min, max } => (0..3).all(|a| p[a] >= min[a] && p[a] <= max[a]),
            Shape::Cylinder {
                axis,
                center,
                radius,
                range,
            } => {
                let (u, v) = (p[(axis + 1) % 3] - center[0], p[(axis + 2) % 3] - center[1]);
                p[axis] >= range.0 && p[axis] <= range.1 && u * u + v * v <= radius * radius
            }
            Shape::Sphere { center, radius } => {
                (0..3).map(|a| (p[a] - center[a]).powi(2)).sum::<f64>() <= radius * radius
            }
        }
    }

    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        match *self {
            Shape::Box { min, max } => (min, max),
            Shape::Cylinder {
                axis,
                center,
                radius,
                range,
            } => {
                let mut min = [0.0; 3];
                let mut max = [0.0; 3];
                min[axis] = range.0;
                max[axis] = range.1;
                for (k, c) in center.iter().enumerate() {
                    let a = (axis + 1 + k) % 3;
                    min[a] = c - radius;
                    max[a] = c + radius;
                }
                (min, max)
            }
            Shape::Sphere { center, radius } => {
                (center.map(|c| c - radius), center.map(|c| c + radius))
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fill {
    Pec,
    Dielectric { eps_r: f64, sigma: f64 },
}

#[derive(Debug, Clone, Copy)]
pub struct Object {
    pub shape: Shape,
    pub fill: Fill,
}

/// A box with perfectly conducting walls and objects in it, a later one
/// over an earlier where they overlap.
#[derive(Debug, Clone)]
pub struct Scene {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub objects: Vec<Object>,
}

impl Scene {
    pub fn fill(&self, p: [f64; 3]) -> Option<Fill> {
        self.objects
            .iter()
            .rev()
            .find(|object| object.shape.contains(p))
            .map(|object| object.fill)
    }

    pub fn pec(&self, p: [f64; 3]) -> bool {
        self.fill(p) == Some(Fill::Pec)
    }

    /// Relative permittivity and conductivity at `p`; a conductor counts as
    /// vacuum, its edges being removed.
    pub fn medium(&self, p: [f64; 3]) -> (f64, f64) {
        match self.fill(p) {
            Some(Fill::Dielectric { eps_r, sigma }) => (eps_r, sigma),
            _ => (1.0, 0.0),
        }
    }

    /// The largest relative permittivity anywhere.
    pub fn max_eps(&self) -> f64 {
        self.objects
            .iter()
            .map(|object| match object.fill {
                Fill::Dielectric { eps_r, .. } => eps_r,
                Fill::Pec => 1.0,
            })
            .fold(1.0, f64::max)
    }
}
