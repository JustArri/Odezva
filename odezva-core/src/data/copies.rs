//! Nodes that copy their contents: arrays on a lattice, mirrors, turns
//! about an axis and point groups (`book/src/design/geometry-tree.md`).
//! Each gives a list of maps in its own frame, the identity first, so
//! copy 0 is where the contents are drawn.

use crate::{
    Real,
    data::{
        domain::Dimension,
        field::{FieldSet, FieldSpec, Quantity},
        geometry::{Axis, Point},
        node::NodeId,
        object::profile_axes,
        transform::Affine,
    },
    expressions::{
        CopyIndex,
        engine::{ExpressionValue, VariableDependencies},
    },
};
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// The most copies one node makes, against typing a count too large.
pub const MAX_COPIES: usize = 10_000;

pub static COUNT: FieldSpec = FieldSpec::constant("count", Quantity::Dimensionless).positive();

/// One direction of an array's lattice: `count` copies, each `step` from
/// the one before.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatticeStep<F> {
    pub count: F,
    /// Absent axes are 0.
    pub step: Point<F>,
}

impl<F> FieldSet<F> for LatticeStep<F> {
    type With<G> = LatticeStep<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = vec![("count".to_owned(), &COUNT, &self.count)];
        fields.extend(self.step.prefixed_fields("step."));
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> LatticeStep<G> {
        LatticeStep {
            count: f(&COUNT, self.count),
            step: self.step.map(f),
        }
    }
}

/// A point group about an axis: Cₙ turns by 360°/n, Cₙᵥ adds n mirror
/// planes through the axis, the first holding the axis' first other axis
/// ([`profile_axes`]); Cs is that one mirror plane alone.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PointGroup {
    C2,
    C3,
    C4,
    C5,
    C6,
    C7,
    C8,
    C2v,
    C3v,
    C4v,
    C5v,
    C6v,
    C7v,
    C8v,
    Cs,
}

impl PointGroup {
    /// Its turns (1 for Cs) and whether it has mirror planes.
    pub fn parts(self) -> (usize, bool) {
        use PointGroup::*;
        match self {
            C2 => (2, false),
            C3 => (3, false),
            C4 => (4, false),
            C5 => (5, false),
            C6 => (6, false),
            C7 => (7, false),
            C8 => (8, false),
            C2v => (2, true),
            C3v => (3, true),
            C4v => (4, true),
            C5v => (5, true),
            C6v => (6, true),
            C7v => (7, true),
            C8v => (8, true),
            Cs => (1, true),
        }
    }
}

/// A turn by `angle` about `axis` through `origin`, turning its first
/// other axis towards its second, as transforms turn.
fn turn(axis: Axis, origin: [Real; 3], angle: Real) -> Affine {
    let [u, v] = profile_axes(axis).map(index);
    let (sin, cos) = angle.sin_cos();
    let mut matrix = [[0.0; 3]; 3];
    matrix[index(axis)][index(axis)] = 1.0;
    matrix[u][u] = cos;
    matrix[u][v] = -sin;
    matrix[v][u] = sin;
    matrix[v][v] = cos;
    about(matrix, origin)
}

/// The mirror across the plane through `origin` normal to `normal`.
fn mirror(normal: Axis, origin: [Real; 3]) -> Affine {
    let mut matrix = Affine::IDENTITY.matrix;
    matrix[index(normal)][index(normal)] = -1.0;
    about(matrix, origin)
}

/// `matrix` acting about `origin` rather than about 0.
fn about(matrix: [[Real; 3]; 3], origin: [Real; 3]) -> Affine {
    let linear = Affine {
        matrix,
        offset: [0.0; 3],
    };
    let turned = linear.apply(origin);
    Affine {
        matrix,
        offset: std::array::from_fn(|i| origin[i] - turned[i]),
    }
}

fn index(axis: Axis) -> usize {
    match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

fn xyz(point: Option<&Point<Real>>) -> [Real; 3] {
    point.map_or([0.0; 3], |p| {
        [p.x.unwrap_or(0.0), p.y.unwrap_or(0.0), p.z.unwrap_or(0.0)]
    })
}

/// A count's value as a whole number of copies.
pub fn whole(count: Real, path: &str) -> Result<usize, String> {
    if count.fract() != 0.0 || count < 1.0 {
        return Err(format!(
            "{path} must be a whole number of at least 1, not {count}"
        ));
    }
    if count > MAX_COPIES as Real {
        return Err(format!("{path} is {count}; at most {MAX_COPIES} copies"));
    }
    Ok(count as usize)
}

/// What a copy node does, with its values in SI units.
#[derive(Debug, Clone, PartialEq)]
pub enum Copying {
    Array(Vec<LatticeStep<Real>>),
    Mirror {
        axis: Axis,
        origin: Option<Point<Real>>,
    },
    Polar {
        axis: Axis,
        origin: Option<Point<Real>>,
        count: Real,
    },
    Symmetric {
        group: PointGroup,
        axis: Axis,
        origin: Option<Point<Real>>,
    },
}

impl Copying {
    /// Its copies' maps in the node's frame, the identity first, with each
    /// copy's index (an array's per direction, others' one number).
    pub fn maps(&self) -> Result<Vec<(Vec<usize>, Affine)>, String> {
        match self {
            Copying::Array(steps) => {
                let mut copies = vec![(Vec::new(), Affine::IDENTITY)];
                for (k, step) in steps.iter().enumerate() {
                    let count = whole(step.count, &format!("steps[{k}].count"))?;
                    let delta = xyz(Some(&step.step));
                    let mut next = Vec::new();
                    for (index, map) in &copies {
                        for i in 0..count {
                            let mut index = index.clone();
                            index.push(i);
                            let mut map = *map;
                            for (offset, d) in map.offset.iter_mut().zip(delta) {
                                *offset += i as Real * d;
                            }
                            next.push((index, map));
                        }
                    }
                    if next.len() > MAX_COPIES {
                        return Err(format!(
                            "the steps make {} copies; at most {MAX_COPIES}",
                            next.len()
                        ));
                    }
                    copies = next;
                }
                Ok(copies)
            }
            Copying::Mirror { axis, origin } => Ok(vec![
                (vec![0], Affine::IDENTITY),
                (vec![1], mirror(*axis, xyz(origin.as_ref()))),
            ]),
            Copying::Polar {
                axis,
                origin,
                count,
            } => {
                let n = whole(*count, "count")?;
                let origin = xyz(origin.as_ref());
                Ok((0..n)
                    .map(|k| (vec![k], turn(*axis, origin, TAU * k as Real / n as Real)))
                    .collect())
            }
            Copying::Symmetric {
                group,
                axis,
                origin,
            } => {
                let (n, mirrored) = group.parts();
                let origin = xyz(origin.as_ref());
                let turns: Vec<Affine> = (0..n)
                    .map(|k| turn(*axis, origin, TAU * k as Real / n as Real))
                    .collect();
                let mut maps = turns.clone();
                if mirrored {
                    let plane = mirror(profile_axes(*axis)[1], origin);
                    maps.extend(turns.iter().map(|turned| turned.then_after(&plane)));
                }
                Ok(maps
                    .into_iter()
                    .enumerate()
                    .map(|(k, map)| (vec![k], map))
                    .collect())
            }
        }
    }
}

/// The copy indices where a node is, and the copy nodes that set them: an
/// array sets `$i`, `$j` and `$k`, the others `$n`; an inner node hides an
/// outer one of its kind.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Binding {
    pub copy: CopyIndex,
    pub array: Option<NodeId>,
    pub turns: Option<NodeId>,
}

impl Binding {
    /// Inside copy `index` of copy node `id`.
    pub fn inside(self, id: NodeId, array: bool, index: &[usize]) -> Self {
        let at = |k: usize| index.get(k).map_or(0, |&i| i as u32);
        if array {
            Self {
                copy: CopyIndex {
                    i: at(0),
                    j: at(1),
                    k: at(2),
                    ..self.copy
                },
                array: Some(id),
                ..self
            }
        } else {
            Self {
                copy: CopyIndex {
                    n: at(0),
                    ..self.copy
                },
                turns: Some(id),
                ..self
            }
        }
    }

    /// The copy nodes whose indices `used` reads, and the indices it reads
    /// that no node around sets (they are 0).
    pub fn owners(self, used: VariableDependencies) -> (Vec<NodeId>, Vec<&'static str>) {
        let mut owners = Vec::new();
        let mut unset = Vec::new();
        let array = [(used.i, "$i"), (used.j, "$j"), (used.k, "$k")];
        for (read, name, owner) in array
            .into_iter()
            .map(|(read, name)| (read, name, self.array))
            .chain([(used.n, "$n", self.turns)])
        {
            match (read, owner) {
                (false, _) => {}
                (true, Some(id)) => {
                    if !owners.contains(&id) {
                        owners.push(id);
                    }
                }
                (true, None) => unset.push(name),
            }
        }
        (owners, unset)
    }
}

/// A copy's name: `name[2]`, or `name[2,3]` in an array.
pub fn copy_name(name: &str, index: &[usize]) -> String {
    let index: Vec<String> = index.iter().map(usize::to_string).collect();
    format!("{name}[{}]", index.join(","))
}

/// Checks a copy node's axis for the project: polar and symmetric nodes
/// turn about y in 2D, and none exist in 1D but arrays and mirrors.
pub fn check_copy_axis(
    kind: &str,
    axis: Axis,
    turns: bool,
    dimension: Dimension,
) -> Result<(), String> {
    match dimension {
        Dimension::One if turns => Err(format!("a {kind} needs a 2D or 3D project")),
        Dimension::One if axis != Axis::Z => Err(format!("a {kind} in a 1D project is across z")),
        Dimension::Two if turns && axis != Axis::Y => Err(format!(
            "a {kind} in a 2D project turns about y, in the x–z plane"
        )),
        Dimension::Two if !turns && axis == Axis::Y => {
            Err(format!("a {kind} in a 2D project is across x or z"))
        }
        _ => Ok(()),
    }
}

/// Points of copy nodes may leave out axes (they are 0), but give none the
/// project lacks.
pub fn check_partial_point<F>(
    point: &Point<F>,
    dimension: Dimension,
    what: &str,
) -> Result<(), String> {
    if point.anchor.is_some() {
        return Err(format!("{what} takes no anchor"));
    }
    for axis in Axis::ALL {
        if point.get(axis).is_some() && !dimension.has(axis) {
            return Err(format!(
                "{what} gives {}, which {} projects do not have",
                axis.name(),
                dimension.label()
            ));
        }
    }
    Ok(())
}

/// A point's constant value, when every coordinate has one.
pub(crate) fn constant_point(point: &Point<ExpressionValue>) -> Option<Point<Real>> {
    let value = |field: &Option<ExpressionValue>| match field {
        None => Some(None),
        Some(value) => value.constant().map(Some),
    };
    Some(Point::new(
        value(&point.x)?,
        value(&point.y)?,
        value(&point.z)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [Real; 3], b: [Real; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-12)
    }

    #[test]
    fn arrays_step_along_each_direction_in_turn() {
        let copies = Copying::Array(vec![
            LatticeStep {
                count: 3.0,
                step: Point::new(Some(1.0), None, None),
            },
            LatticeStep {
                count: 2.0,
                step: Point::new(Some(0.5), Some(2.0), None),
            },
        ])
        .maps()
        .unwrap();
        assert_eq!(copies.len(), 6);
        assert_eq!(copies[0].0, vec![0, 0]);
        let (index, map) = &copies[5];
        assert_eq!(index, &vec![2, 1]);
        assert!(close(map.apply([0.0; 3]), [2.5, 2.0, 0.0]));
    }

    #[test]
    fn c4v_turns_and_mirrors_about_its_axis() {
        let copies = Copying::Symmetric {
            group: PointGroup::C4v,
            axis: Axis::Z,
            origin: Some(Point::new(Some(1.0), Some(1.0), None)),
        }
        .maps()
        .unwrap();
        assert_eq!(copies.len(), 8);
        let images: Vec<[Real; 3]> = copies
            .iter()
            .map(|(_, m)| m.apply([2.0, 1.5, 0.3]))
            .collect();
        assert!(close(images[0], [2.0, 1.5, 0.3]));
        // A quarter turn takes +x to +y about (1, 1).
        assert!(close(images[1], [0.5, 2.0, 0.3]));
        // The first mirror plane holds the axis and x: y flips.
        assert!(close(images[4], [2.0, 0.5, 0.3]));
        assert!(
            copies
                .iter()
                .all(|(_, m)| close(m.apply([1.0, 1.0, 0.7]), [1.0, 1.0, 0.7]))
        );
    }

    #[test]
    fn counts_must_be_whole_and_bounded() {
        let polar = |count| Copying::Polar {
            axis: Axis::Y,
            origin: None,
            count,
        };
        assert!(polar(2.5).maps().is_err());
        assert!(polar(0.0).maps().is_err());
        assert!(polar(20_000.0).maps().is_err());
        assert_eq!(polar(3.0).maps().unwrap().len(), 3);
    }
}
