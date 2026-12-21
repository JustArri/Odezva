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

pub static STATES: FieldSpec = FieldSpec::varying(
    "states",
    Quantity::Dimensionless,
    crate::expressions::engine::VariableDependencies {
        i: true,
        j: true,
        k: true,
        ..crate::expressions::engine::VariableDependencies::NONE
    },
);

pub static CORNER_WIDTH: FieldSpec = FieldSpec::constant("width", Quantity::Length).positive();

/// What decides each copy's state in an array: a mask, or an expression of
/// the copy's indices. A copy's state is `$m` in the contents' fields.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cells<F> {
    /// A mask's name: each copy takes its cell's state. Its size must be
    /// the array's counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<String>,
    /// Without a mask: each copy's state, from `$i`, `$j` and `$k`,
    /// rounded to a whole number of at least 0.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub states: Option<F>,
    /// Whether a copy in state 0 is left out, its elements and outputs
    /// with it.
    #[serde(default = "yes", skip_serializing_if = "is_yes")]
    pub absent: bool,
    /// What happens where two copies there meet only at a corner; as
    /// drawn when absent.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub corners: Option<Corners<F>>,
}

fn none<T>() -> Option<T> {
    None
}

fn yes() -> bool {
    true
}

fn is_yes(value: &bool) -> bool {
    *value
}

/// Where two present copies meet only at a corner, a contact of no width.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Corners<F> {
    pub kind: CornerKind,
    /// The bridge's side, or the gap's.
    pub width: F,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CornerKind {
    /// A square of the cell's material, `width` across, at each such
    /// corner: diagonal neighbors always connect.
    Join,
    /// A square `width` across cut from each such corner: they never do.
    Separate,
}

impl<F> FieldSet<F> for Cells<F> {
    type With<G> = Cells<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let mut fields = Vec::new();
        if let Some(states) = &self.states {
            fields.push(("cells.states".to_owned(), &STATES, states));
        }
        if let Some(corners) = &self.corners {
            fields.push((
                "cells.corners.width".to_owned(),
                &CORNER_WIDTH,
                &corners.width,
            ));
        }
        fields
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> Cells<G> {
        Cells {
            mask: self.mask,
            states: self.states.map(|states| f(&STATES, states)),
            absent: self.absent,
            corners: self.corners.map(|corners| Corners {
                kind: corners.kind,
                width: f(&CORNER_WIDTH, corners.width),
            }),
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
    /// Inside copy `index` of copy node `id`, in state `state` (an
    /// array's).
    pub fn inside(self, id: NodeId, array: bool, index: &[usize], state: u32) -> Self {
        let at = |k: usize| index.get(k).map_or(0, |&i| i as u32);
        if array {
            Self {
                copy: CopyIndex {
                    i: at(0),
                    j: at(1),
                    k: at(2),
                    m: state,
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
        let array = [
            (used.i, "$i"),
            (used.j, "$j"),
            (used.k, "$k"),
            (used.m, "$m"),
        ];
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

/// Each of an array's copies' state, in the order of `indices`, from its
/// cells: `None` without cells, every copy then in state 0.
pub(crate) fn cell_states(
    cells: Option<&Cells<crate::data::field::ExprField>>,
    indices: &[&[usize]],
    engine: &crate::expressions::engine::Engine,
    masks: &crate::data::mask::Masks,
) -> Result<Option<Vec<u32>>, String> {
    let Some(cells) = cells else {
        return Ok(None);
    };
    if let Some(name) = &cells.mask {
        let (_, mask) = masks
            .by_name(name)
            .ok_or_else(|| format!("there is no mask `{name}`"))?;
        let states = mask
            .states()
            .map_err(|error| format!("mask `{name}`: {error}"))?;
        let counts = |index: &[usize]| index.len();
        return indices
            .iter()
            .map(|index| {
                let inside = counts(index) == mask.size.len()
                    && index.iter().zip(&mask.size).all(|(i, n)| i < n);
                if inside {
                    Ok(states[mask.linear(index)])
                } else {
                    Err(format!(
                        "mask `{name}` is {} cells; the array's counts must be the same",
                        mask.size
                            .iter()
                            .map(usize::to_string)
                            .collect::<Vec<_>>()
                            .join(" × ")
                    ))
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Some);
    }
    let Some(states) = cells.states else {
        return Ok(None);
    };
    indices
        .iter()
        .map(|index| {
            let at = |k: usize| index.get(k).map_or(0, |&i| i as u32);
            let copy = CopyIndex {
                i: at(0),
                j: at(1),
                k: at(2),
                ..CopyIndex::ZERO
            };
            match states.value_at(&STATES, engine, copy) {
                ExpressionValue::Value { value } if value.is_finite() && value > -0.5 => {
                    Ok(value.round() as u32)
                }
                ExpressionValue::Value { value } => Err(format!(
                    "cells.states is {value} at copy {}; a state is 0 or more",
                    copy_name("", index)
                )),
                ExpressionValue::Error { message, .. } => Err(format!("cells.states: {message}")),
                _ => Err("cells.states must have one value per copy".to_owned()),
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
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
