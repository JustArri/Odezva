//! Checks where elements, excitations and outputs sit in the geometry:
//! their parents and the anchors of their points. Paths in requests are
//! stored as ids.

use crate::{
    Real,
    data::{
        anchors::{
            Ends, Feature, Flat, Placing, Spot, bounds_feature, check_name, check_wire_name,
            feature, frame_axes, gap, is_bounds_name, keeps_axes, keeps_axis, place, wire_features,
        },
        copies::constant_point,
        domain::Dimension,
        excitation::ExcitationKind,
        field::{ExprField, FieldSet, Quantity, field_values},
        geometry::{Anchor, Axis, Point},
        model::{IssueCode, IssueTarget, ModelElement, ModelIssue},
        node::{NodeId, NodeKind, NodeRef, Place},
        object::Shape,
        output::OutputKind,
        project::{ProjectDefinition, ProjectError},
        setup::Switchable,
        shapes::constant_shape,
        transform::{Affine, constant_transform},
    },
    expressions::engine::ExpressionValue,
};
use std::collections::{BTreeMap, BTreeSet};

/// An element, excitation or output, with where it sits.
pub(crate) struct Load {
    pub entity: Switchable,
    /// `element 'feed'`.
    pub label: String,
    pub parent: Option<NodeId>,
    /// Whether it is itself enabled.
    pub enabled: bool,
    /// Its own tags.
    pub tags: Vec<String>,
    /// The nodes its points anchor to.
    pub anchors: BTreeSet<NodeId>,
}

fn anchored<F>(spots: Vec<Spot<'_, F>>) -> BTreeSet<NodeId> {
    spots
        .into_iter()
        .flat_map(|mut spot| {
            spot.points()
                .into_iter()
                .filter_map(|(_, point)| match &point.anchor {
                    Some(Anchor {
                        node: NodeRef::Id(id),
                        ..
                    }) => Some(*id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// What a gap check needs of one end: whether it gives coordinates, and
/// its anchor.
pub(crate) type End = (bool, Option<Anchor>);

pub(crate) fn end_of<F>(point: &Point<F>) -> End {
    (
        point.x.is_some() || point.y.is_some() || point.z.is_some(),
        point.anchor.clone(),
    )
}

impl ProjectDefinition {
    /// An object's shape, or the solid an extrude or a revolve makes of
    /// its sheet, with the map from that solid to the node's frame; its
    /// fields' values in SI units. `None` for other nodes, and for a sweep
    /// without one sheet in it.
    /// The shape as stored of an object, or the profile of an extrude's or
    /// a revolve's one sheet.
    pub(crate) fn stored_profile_of(&self, id: NodeId) -> Option<&Shape<ExprField>> {
        let node = self.geometry.get(id)?;
        if let Some(shape) = node.shape() {
            return Some(shape);
        }
        if !node.kind().sweeps() {
            return None;
        }
        let children = self.order.children(Some(id), |id| self.geometry.parent(id));
        let [sheet] = children[..] else {
            return None;
        };
        match self.geometry.get(sheet)?.kind() {
            NodeKind::Sheet { profile, .. } => Some(profile),
            _ => None,
        }
    }

    /// An offset's or a shell's one child, and how far it moves the
    /// child's surface out: the offset's distance, or how far its wall
    /// reaches outside.
    pub(crate) fn wrapped_child(
        &self,
        id: NodeId,
        si: &impl Fn(Quantity) -> Real,
    ) -> Option<(NodeId, Real)> {
        let node = self.geometry.get(id)?;
        if !node.kind().wraps() {
            return None;
        }
        let reach = match field_values(node.kind(), &self.expressions, si) {
            NodeKind::Offset { distance, .. } => distance.constant()?,
            NodeKind::Shell {
                thickness, side, ..
            } => side.reach(thickness.constant()?).0,
            _ => return None,
        };
        let children = self.order.children(Some(id), |id| self.geometry.parent(id));
        let [child] = children[..] else {
            return None;
        };
        Some((child, reach))
    }

    pub(crate) fn solid_of(
        &self,
        id: NodeId,
        si: &impl Fn(Quantity) -> Real,
    ) -> Option<(Shape<ExpressionValue>, Affine)> {
        use crate::data::swept::{Profile, extrusion, revolution};
        let node = self.geometry.get(id)?;
        let length = si(Quantity::Length);
        let sampled = |stored: &Shape<ExprField>, values| {
            crate::data::stretches::sampled(
                stored,
                values,
                &self.expressions,
                length,
                crate::expressions::CopyIndex::ZERO,
            )
        };
        if let Some(shape) = node.shape() {
            let values = field_values(shape, &self.expressions, si);
            return Some((sampled(shape, values), Affine::IDENTITY));
        }
        // An offset's or a shell's are its child's, where the child stays
        // in its frame.
        if let Some((child, _)) = self.wrapped_child(id, si) {
            let inner = self.geometry.get(child)?;
            if inner.place().is_some() || inner.top_level() {
                return None;
            }
            let values = field_values(inner.transform(), &self.expressions, si);
            let map = Affine::of(&constant_transform(&values)?);
            let (shape, frame) = self.solid_of(child, si)?;
            return Some((shape, map.then_after(&frame)));
        }
        if let NodeKind::Loft { .. } = node.kind() {
            return self.loft_of(id, si);
        }
        if !node.kind().sweeps() {
            return None;
        }
        let children = self.order.children(Some(id), |id| self.geometry.parent(id));
        let [sheet] = children[..] else {
            return None;
        };
        let stored = self.geometry.get(sheet)?.kind();
        let NodeKind::Sheet {
            axis, at, profile, ..
        } = field_values(stored, &self.expressions, si)
        else {
            return None;
        };
        let NodeKind::Sheet {
            profile: stored, ..
        } = stored
        else {
            return None;
        };
        let profile = Profile {
            axis,
            at,
            profile: sampled(stored, profile),
        };
        match field_values(node.kind(), &self.expressions, si) {
            NodeKind::Extrude { height, taper, .. } => {
                Some((extrusion(profile, height, taper), Affine::IDENTITY))
            }
            NodeKind::Revolve {
                axis,
                origin,
                start_angle,
                end_angle,
                ..
            } => revolution(profile, axis, origin, start_angle, end_angle).ok(),
            _ => None,
        }
    }
}

impl ProjectDefinition {
    /// A loft's shape for its features: its sheets, and a copy node's
    /// copies of one along the axis, each copy with the first copy's
    /// profile.
    fn loft_of(
        &self,
        id: NodeId,
        si: &impl Fn(Quantity) -> Real,
    ) -> Option<(Shape<ExpressionValue>, Affine)> {
        let node = self.geometry.get(id)?;
        let length = si(Quantity::Length);
        let children = |parent| {
            self.order
                .children(Some(parent), |id| self.geometry.parent(id))
        };
        let mut sections = Vec::new();
        let mut axis = None;
        let mut take = |sheet: NodeId, shift: Real| -> Option<()> {
            let stored = self.geometry.get(sheet)?.kind();
            let NodeKind::Sheet {
                axis: own,
                at,
                profile,
                ..
            } = field_values(stored, &self.expressions, si)
            else {
                return None;
            };
            let NodeKind::Sheet {
                profile: stored, ..
            } = stored
            else {
                return None;
            };
            axis.get_or_insert(own);
            let at = crate::data::swept::combine(
                &at,
                &ExpressionValue::Value { value: shift },
                |a, b| a + b,
            );
            let profile = crate::data::stretches::sampled(
                stored,
                profile,
                &self.expressions,
                length,
                crate::expressions::CopyIndex::ZERO,
            );
            sections.push(crate::data::object::LoftSection { at, profile });
            Some(())
        };
        for child in children(id) {
            let inner = self.geometry.get(child)?;
            if let NodeKind::Sheet { .. } = inner.kind() {
                take(child, 0.0)?;
                continue;
            }
            let Some(Some(copying)) = field_values(inner.kind(), &self.expressions, si).copying()
            else {
                return None;
            };
            for (_, map) in copying.maps().ok()? {
                for sheet in children(child) {
                    let NodeKind::Sheet { axis: own, .. } = self.geometry.get(sheet)?.kind() else {
                        return None;
                    };
                    take(sheet, map.offset[own.index()])?;
                }
            }
        }
        drop(take);
        let NodeKind::Loft { twist, origin, .. } = field_values(node.kind(), &self.expressions, si)
        else {
            return None;
        };
        Some((
            Shape::Loft {
                axis: axis?,
                sections,
                twist,
                origin,
            },
            Affine::IDENTITY,
        ))
    }
}

/// `feature` moved by `map`.
fn mapped(feature: Feature, map: &Affine) -> Feature {
    Feature {
        point: map.apply(feature.point),
        normal: feature
            .normal
            .and_then(|normal| crate::data::anchors::mapped_normal(map, normal)),
        face: feature.face.map(|face| Flat {
            corners: face.corners.into_iter().map(|c| map.apply(c)).collect(),
        }),
        ..feature
    }
}

/// `feature` moved out along its normal by `by`: an offset's or a
/// shell's, of its child's.
fn pushed(feature: Feature, by: Option<&Real>) -> Feature {
    match (by, feature.normal) {
        (Some(by), Some(normal)) => Feature {
            point: std::array::from_fn(|i| feature.point[i] + by * normal[i]),
            face: feature.face.map(|face| Flat {
                corners: face
                    .corners
                    .into_iter()
                    .map(|c| std::array::from_fn(|i| c[i] + by * normal[i]))
                    .collect(),
            }),
            ..feature
        },
        _ => feature,
    }
}

fn invalid(message: String) -> ProjectError {
    ProjectError::InvalidAnchor(message)
}

impl ProjectDefinition {
    /// Every element, excitation and output, with its parent and anchors.
    pub(crate) fn loads(&self) -> Vec<Load> {
        let dimension = self.domain.dimension();
        let mut loads = Vec::new();
        for (id, element) in self.elements.iter() {
            let mut position = element.position().clone();
            let mut end = element.end().cloned();
            let mut spots = vec![Spot::Point {
                path: "position".into(),
                point: &mut position,
                axes: Vec::new(),
            }];
            if let Some(end) = &mut end {
                spots.push(Spot::Point {
                    path: "end".into(),
                    point: end,
                    axes: Vec::new(),
                });
            }
            loads.push(Load {
                entity: Switchable::Element(id),
                label: format!("element '{}'", element.name()),
                parent: element.placing().parent(),
                enabled: element.placing().enabled,
                tags: element.placing().tags.clone(),
                anchors: anchored(spots),
            });
        }
        for (id, excitation) in self.excitations.iter() {
            let mut kind = excitation.kind().clone();
            loads.push(Load {
                entity: Switchable::Excitation(id),
                label: format!("excitation '{}'", excitation.name()),
                parent: excitation.placing().parent(),
                enabled: excitation.placing().enabled,
                tags: excitation.placing().tags.clone(),
                anchors: anchored(kind.spots(dimension)),
            });
        }
        for (id, output) in self.outputs.iter() {
            let mut kind = output.kind().clone();
            loads.push(Load {
                entity: Switchable::Output(id),
                label: format!("output '{}'", output.name()),
                parent: output.placing().parent(),
                enabled: output.placing().enabled,
                tags: output.placing().tags.clone(),
                anchors: anchored(kind.spots(dimension)),
            });
        }
        loads
    }

    /// The drawn board node `id` is in.
    pub(crate) fn drawn_board_of_node(&self, id: NodeId) -> Option<NodeId> {
        let mut at = self.geometry.parent(id);
        while let Some(current) = at {
            let node = self.geometry.get(current)?;
            if let NodeKind::Board { .. } = node.kind() {
                return crate::data::drawn_board::is_drawn(node.kind()).then_some(current);
            }
            at = self.geometry.parent(current);
        }
        None
    }

    /// Checks an anchor of the point at `path` and stores its node by id.
    pub(crate) fn check_anchor(&self, anchor: &mut Anchor, path: &str) -> Result<(), ProjectError> {
        let id = self
            .geometry
            .resolve(&anchor.node)
            .map_err(|_| invalid(format!("{path}: there is no geometry node {}", anchor.node)))?;
        anchor.node = NodeRef::Id(id);
        if let Some(at) = &anchor.at {
            if is_bounds_name(at, self.domain.dimension()) {
                return Ok(());
            }
            let node = self.geometry.get(id).expect("resolved");
            // A drawn board's pads, copper and vias: checked when it draws,
            // else left to the model to report.
            let si = |q| self.units.si_factor(q);
            if let NodeKind::Copper { .. } | NodeKind::Via { .. } = node.kind() {
                let Some(board) = self.drawn_board_of_node(id) else {
                    return Ok(());
                };
                if let Ok(drawn) = crate::data::drawn_board::evaluate(self, board, &si)
                    && let Some(features) = drawn.features.get(&id)
                    && !features.iter().any(|feature| feature.name == at.trim())
                {
                    let names: Vec<&str> = features.iter().map(|f| f.name.as_str()).collect();
                    return Err(invalid(format!(
                        "{path}: {} '{}' has no '{at}'; it has {}",
                        node.kind().name(),
                        self.geometry.path(id),
                        names.join(", ")
                    )));
                }
                return Ok(());
            }
            if let NodeKind::Board { .. } = node.kind() {
                let pads = if crate::data::drawn_board::is_drawn(node.kind()) {
                    match crate::data::drawn_board::evaluate(self, id, &si) {
                        Ok(drawn) => drawn.pads,
                        Err(_) => return Ok(()),
                    }
                } else {
                    let board = self
                        .board_of(id)
                        .map_err(|error| invalid(format!("{path}: {error}")))?;
                    crate::data::board::pad_features(&board)
                };
                if pads.iter().any(|pad| pad.name == at.trim()) {
                    return Ok(());
                }
                let some: Vec<&str> = pads
                    .iter()
                    .filter(|pad| !pad.name.contains('@'))
                    .take(6)
                    .map(|pad| pad.name.as_str())
                    .collect();
                return Err(invalid(format!(
                    "{path}: board '{}' has no pad '{at}'; its pads are named by \
                     reference and number ({}…), `@layer` drops one to a copper layer",
                    self.geometry.path(id),
                    some.join(", ")
                )));
            }
            if let NodeKind::Wire { path: points, .. } = node.kind() {
                return check_wire_name(&crate::data::stretches::counts(points), at)
                    .map_err(|error| invalid(format!("{path}: {error}")));
            }
            let Some((shape, _)) = self.solid_of(id, &|_| 1.0) else {
                return Err(invalid(format!(
                    "{path}: {} '{}' has no '{at}': it names no features of its own, \
                     only its bounds' (center, x_min, x_max·z_min, …), and its origin without \
                     `at`",
                    node.kind().name(),
                    self.geometry.path(id)
                )));
            };
            check_name(&shape, self.domain.dimension(), at)
                .map_err(|error| invalid(format!("{path}: {error}")))?;
        }
        Ok(())
    }

    /// Checks the anchors of `spots` and stores their nodes by id.
    pub(crate) fn check_spots<F>(&self, spots: Vec<Spot<'_, F>>) -> Result<(), ProjectError> {
        for mut spot in spots {
            for (path, point) in spot.points() {
                if let Some(anchor) = &mut point.anchor {
                    self.check_anchor(anchor, &format!("{path}.anchor"))?;
                }
            }
        }
        Ok(())
    }

    /// Checks a parent and a gap, given the two ends of what may span it,
    /// and stores the parent by id.
    pub(crate) fn check_placing(
        &self,
        placing: &mut Placing,
        ends: Option<[Option<End>; 2]>,
    ) -> Result<(), ProjectError> {
        if let Some(parent) = &placing.parent {
            let id = self.geometry.resolve(parent)?;
            placing.parent = Some(NodeRef::Id(id));
        }
        placing.tags = crate::data::node::check_tags(std::mem::take(&mut placing.tags))?;
        if !placing.gap {
            return Ok(());
        }
        let dimension = self.domain.dimension();
        if dimension == Dimension::One {
            return Err(invalid(
                "1D elements, ports and sources sit at a point: there is no gap to span".into(),
            ));
        }
        let Some([Some(position), Some(end)]) = ends else {
            return Err(invalid(
                "a gap is spanned by elements, discrete ports, sources and voltages with a \
                 position and an end"
                    .into(),
            ));
        };
        for (path, (offset, anchor)) in [("position", position), ("end", end)] {
            let Some(Anchor { node, at: Some(at) }) = anchor else {
                return Err(invalid(format!(
                    "{path}: a gap's ends anchor flat faces, with `at`"
                )));
            };
            if offset {
                return Err(invalid(format!(
                    "{path}: a gap's ends take no coordinates; they lie where the faces overlap"
                )));
            }
            let id = self.geometry.resolve(&node)?;
            let Some((shape, _)) = self.solid_of(id, &|_| 1.0) else {
                return Err(invalid(format!(
                    "{path}: '{at}' of '{}' is no face of a solid; a gap spans the flat faces \
                     of boxes, polygons and extrusions, and a board's pads are anchored as points",
                    self.geometry.path(id)
                )));
            };
            let zeros = shape.clone().map(&mut |_, _| 0.0);
            let layout = self
                .stored_profile_of(id)
                .and_then(crate::data::stretches::layout);
            if feature(&zeros, dimension, &at, layout.as_ref())
                .is_none_or(|feature| feature.face.is_none())
            {
                return Err(invalid(format!(
                    "{path}: '{at}' of '{}' is not a flat face; a gap spans the flat faces of \
                     boxes, polygons and extrusions",
                    self.geometry.path(id)
                )));
            }
        }
        Ok(())
    }

    /// What `delete_node` of `ids` would leave hanging: loads inside them,
    /// which go only `with_contents`, and anchors from loads that stay.
    /// Returns the loads to delete.
    pub(crate) fn loads_in(
        &self,
        ids: &BTreeSet<NodeId>,
        with_contents: bool,
        what: &str,
    ) -> Result<Vec<Switchable>, ProjectError> {
        let loads = self.loads();
        let inside: Vec<&Load> = loads
            .iter()
            .filter(|load| load.parent.is_some_and(|parent| ids.contains(&parent)))
            .collect();
        if !inside.is_empty() && !with_contents {
            return Err(ProjectError::InUse {
                entity: what.to_owned(),
                users: inside.iter().map(|load| load.label.clone()).collect(),
            });
        }
        let anchoring: Vec<String> = loads
            .iter()
            .filter(|load| !inside.iter().any(|gone| gone.entity == load.entity))
            .filter(|load| !load.anchors.is_disjoint(ids))
            .map(|load| load.label.clone())
            .collect();
        if !anchoring.is_empty() {
            return Err(ProjectError::InUse {
                entity: what.to_owned(),
                users: anchoring,
            });
        }
        Ok(inside.iter().map(|load| load.entity).collect())
    }

    /// Checks loaded loads: their parents and anchors name nodes that exist,
    /// by id, and their features and gaps are possible.
    pub(crate) fn validate_places(&self) -> Result<(), String> {
        let dimension = self.domain.dimension();
        let check = |label: String,
                     placing: &Placing,
                     spots: Vec<Spot<'_, _>>,
                     ends: Option<[Option<End>; 2]>| {
            let mut placing = placing.clone();
            let fail = |error: ProjectError| format!("{label}: {error}");
            if matches!(placing.parent, Some(NodeRef::Path(_))) {
                return Err(format!("{label}: a stored parent is an id"));
            }
            self.check_spots(spots).map_err(fail)?;
            self.check_placing(&mut placing, ends).map_err(fail)
        };
        for (_, element) in self.elements.iter() {
            let mut position = element.position().clone();
            let mut end = element.end().cloned();
            let ends = [Some(end_of(element.position())), element.end().map(end_of)];
            let mut spots = vec![Spot::Point {
                path: "position".into(),
                point: &mut position,
                axes: Vec::new(),
            }];
            if let Some(end) = &mut end {
                spots.push(Spot::Point {
                    path: "end".into(),
                    point: end,
                    axes: Vec::new(),
                });
            }
            check(
                format!("element '{}'", element.name()),
                element.placing(),
                spots,
                Some(ends),
            )?;
        }
        for (_, excitation) in self.excitations.iter() {
            let mut kind = excitation.kind().clone();
            let mut ends_kind = excitation.kind().clone();
            let ends = ends_kind
                .ends_mut()
                .map(|(position, end)| [Some(end_of(position)), end.map(|end| end_of(end))]);
            check(
                format!("excitation '{}'", excitation.name()),
                excitation.placing(),
                kind.spots(dimension),
                ends,
            )?;
        }
        for (_, output) in self.outputs.iter() {
            let mut kind = output.kind().clone();
            let mut ends_kind = output.kind().clone();
            let ends = ends_kind
                .ends_mut()
                .map(|(position, end)| [Some(end_of(position)), end.map(|end| end_of(end))]);
            check(
                format!("output '{}'", output.name()),
                output.placing(),
                kind.spots(dimension),
                ends,
            )?;
        }
        Ok(())
    }
}

/// A box in meters: its low and high corners.
pub(crate) type Extent = ([Real; 3], [Real; 3]);

fn joined(a: Option<Extent>, b: Option<Extent>) -> Option<Extent> {
    match (a, b) {
        (Some((a0, a1)), Some((b0, b1))) => Some((
            std::array::from_fn(|i| a0[i].min(b0[i])),
            std::array::from_fn(|i| a1[i].max(b1[i])),
        )),
        (a, None) => a,
        (None, b) => b,
    }
}

fn overlapped(a: Option<Extent>, b: Option<Extent>) -> Option<Extent> {
    let ((a0, a1), (b0, b1)) = (a?, b?);
    let low: [Real; 3] = std::array::from_fn(|i| a0[i].max(b0[i]));
    let high: [Real; 3] = std::array::from_fn(|i| a1[i].min(b1[i]));
    (0..3).all(|i| low[i] <= high[i]).then_some((low, high))
}

/// The box around `extent` moved by `map`.
fn moved_extent((low, high): Extent, map: &Affine) -> Extent {
    let corners = (0..8).map(|k| {
        map.apply(std::array::from_fn(|i| {
            if k >> i & 1 == 1 { high[i] } else { low[i] }
        }))
    });
    corners.fold(
        ([Real::INFINITY; 3], [Real::NEG_INFINITY; 3]),
        |(low, high), p| {
            (
                std::array::from_fn(|i| low[i].min(p[i])),
                std::array::from_fn(|i| high[i].max(p[i])),
            )
        },
    )
}

/// Works out every node's map, placements included, and its bounds:
/// each once, on demand, as placements need others'.
struct Resolver<'a> {
    placer: &'a Placer,
    definition: &'a ProjectDefinition,
    si: &'a dyn Fn(Quantity) -> Real,
    /// Each node's map from its own frame to its parent's, or to the
    /// world for a top-level node.
    local: BTreeMap<NodeId, Option<Affine>>,
    world: BTreeMap<NodeId, Option<Affine>>,
    extents: BTreeMap<NodeId, Option<Extent>>,
    /// The nodes whose placement is being worked out, outermost first.
    stack: Vec<NodeId>,
    /// Why a node could not be placed.
    failures: BTreeMap<NodeId, String>,
    /// The nodes whose placements come back to themselves.
    cycles: BTreeSet<NodeId>,
}

/// A 180° turn about a frame's u (about v in 2D, where turning about u
/// would mirror the plane): a frame turned to face another.
fn facing(dimension: Dimension) -> Affine {
    let d = match dimension {
        Dimension::Two => [-1.0, 1.0, -1.0],
        _ => [1.0, -1.0, -1.0],
    };
    Affine {
        matrix: std::array::from_fn(|i| std::array::from_fn(|j| if i == j { d[i] } else { 0.0 })),
        offset: [0.0; 3],
    }
}

/// The map from a frame's coordinates (u, v, w) to its node's.
fn frame_map(point: [Real; 3], axes: &[[Real; 3]; 3]) -> Affine {
    Affine {
        matrix: std::array::from_fn(|i| std::array::from_fn(|a| axes[a][i])),
        offset: point,
    }
}

impl Resolver<'_> {
    fn dimension(&self) -> Dimension {
        self.placer.dimension
    }

    /// The node's own transform, when constant.
    fn transform(&self, id: NodeId) -> Option<Affine> {
        let node = self.definition.geometry.get(id)?;
        let values = field_values(node.transform(), &self.definition.expressions, self.si);
        Some(Affine::of(&constant_transform(&values)?))
    }

    /// Feature `at` of node `id`, its own or its bounds', in its frame.
    fn feature(&mut self, id: NodeId, at: &str) -> Result<Feature, String> {
        let own = self.placer.own_feature(id, at);
        if own.is_err() && is_bounds_name(at, self.dimension()) {
            return match self.extent(id) {
                Some((low, high)) => bounds_feature(low, high, self.dimension(), at)
                    .ok_or_else(|| format!("'{}' has no '{at}'", self.placer.paths[&id])),
                None => Err(format!(
                    "'{}' has no bounds yet: nothing in it has a constant size",
                    self.placer.paths[&id]
                )),
            };
        }
        own
    }

    /// The frame of `feature` of a node whose map is `map`, in the world,
    /// with unit axes, turned but neither scaled nor mirrored.
    fn world_frame(&self, map: &Affine, feature: &Feature) -> Option<Affine> {
        let dimension = self.dimension();
        let [u, _, w] = frame_axes(feature.normal, dimension);
        let w = crate::data::anchors::mapped_normal(map, w)?;
        let u = match dimension {
            Dimension::Two => frame_axes(Some(w), dimension)[0],
            _ => {
                let origin = map.apply([0.0; 3]);
                let tip = map.apply(u);
                let along: [Real; 3] = std::array::from_fn(|i| tip[i] - origin[i]);
                let d: Real = (0..3).map(|i| along[i] * w[i]).sum();
                let across: [Real; 3] = std::array::from_fn(|i| along[i] - d * w[i]);
                let length = (0..3).map(|i| across[i] * across[i]).sum::<Real>().sqrt();
                if length <= 1e-12 {
                    frame_axes(Some(w), dimension)[0]
                } else {
                    across.map(|v| v / length)
                }
            }
        };
        let v = [
            w[1] * u[2] - w[2] * u[1],
            w[2] * u[0] - w[0] * u[2],
            w[0] * u[1] - w[1] * u[0],
        ];
        Some(frame_map(map.apply(feature.point), &[u, v, w]))
    }

    /// The node's map to its parent's frame (to the world, top level).
    fn local(&mut self, id: NodeId) -> Option<Affine> {
        if let Some(local) = self.local.get(&id) {
            return *local;
        }
        let node = self.definition.geometry.get(id)?;
        let Some(place) = node.place().cloned() else {
            let local = self.transform(id);
            self.local.insert(id, local);
            return local;
        };
        if let Some(at) = self.stack.iter().position(|&other| other == id) {
            let chain: Vec<String> = self.stack[at..]
                .iter()
                .chain([&id])
                .map(|other| format!("'{}'", self.placer.paths[other]))
                .collect();
            self.failures.insert(
                id,
                format!("its placement comes back to itself: {}", chain.join(" → ")),
            );
            self.cycles.insert(id);
            return None;
        }
        self.stack.push(id);
        let placed = self.placed(id, &place);
        self.stack.pop();
        let local = match placed {
            Ok(local) => Some(local),
            Err(message) => {
                self.failures.entry(id).or_insert(message);
                None
            }
        };
        self.local.insert(id, local);
        local
    }

    fn placed(&mut self, id: NodeId, place: &crate::data::node::Place) -> Result<Affine, String> {
        let target = self.placer.id(&place.on.node)?;
        let feature = match &place.on.at {
            Some(at) => self.feature(target, at)?,
            None => Feature::at("", [0.0; 3]),
        };
        let path = |me: &Self, id: NodeId| me.placer.paths[&id].clone();
        let map = self
            .world(target)
            .ok_or_else(|| format!("where '{}' is is not known", path(self, target)))?;
        let frame = self
            .world_frame(&map, &feature)
            .ok_or_else(|| format!("'{}' is flattened to nothing there", path(self, target)))?;
        let own = self
            .transform(id)
            .ok_or("its transform has no constant value")?;
        let mut placed = frame.then_after(&own);
        if let Some(by) = &place.by {
            let feature = self.feature(id, by)?;
            let mine = frame_map(feature.point, &frame_axes(feature.normal, self.dimension()));
            placed = placed
                .then_after(&facing(self.dimension()))
                .then_after(&mine.inverse().ok_or("its own feature has no frame")?);
        }
        let node = self.definition.geometry.get(id).expect("listed");
        if node.top_level() {
            return Ok(placed);
        }
        let outer = match node_parent(self.definition, id) {
            Some(parent) => self
                .world(parent)
                .ok_or_else(|| format!("where '{}' is is not known", path(self, parent)))?,
            None => Affine::IDENTITY,
        };
        Ok(outer
            .inverse()
            .ok_or("the nodes it is in flatten it")?
            .then_after(&placed))
    }

    /// The node's map from its own frame to the world.
    fn world(&mut self, id: NodeId) -> Option<Affine> {
        if let Some(world) = self.world.get(&id) {
            return *world;
        }
        let local = self.local(id);
        let node = self.definition.geometry.get(id)?;
        let world = match node_parent(self.definition, id) {
            Some(parent) if !node.top_level() => self
                .world(parent)
                .zip(local)
                .map(|(outer, local)| outer.then_after(&local)),
            _ => local,
        };
        self.world.insert(id, world);
        world
    }

    /// The box around node `id` in its own frame, before its transform:
    /// its own shape, points, mesh or board, and its enabled contents with
    /// their transforms, every copy of a copy node's; a boolean's as its
    /// operation allows. `None` while empty or not constant.
    fn extent(&mut self, id: NodeId) -> Option<Extent> {
        if let Some(extent) = self.extents.get(&id) {
            return *extent;
        }
        // A guard against coming back through a placement.
        self.extents.insert(id, None);
        let definition = self.definition;
        let nodes = &definition.geometry;
        let node = nodes.get(id)?;
        let si = self.si;
        let dimension = definition.domain.dimension();
        let corners = |b: crate::data::geometry::Bounds| {
            let xyz =
                |p: &Point<Real>| [p.x.unwrap_or(0.0), p.y.unwrap_or(0.0), p.z.unwrap_or(0.0)];
            (xyz(&b.min), xyz(&b.max))
        };
        let own = match node.kind() {
            NodeKind::Sheet { .. } => {
                match field_values(node.kind(), &definition.expressions, si) {
                    NodeKind::Sheet {
                        axis, at, profile, ..
                    } => at
                        .constant()
                        .zip(constant_shape(&profile))
                        .and_then(|(at, profile)| {
                            crate::data::shapes::Outline::sheet(axis, at, &profile, dimension)
                                .ok()
                                .map(|outline| corners(outline.bounds()))
                        }),
                    _ => None,
                }
            }
            NodeKind::Wire { .. } => self.placer.wires.get(&id).and_then(|(points, ..)| {
                let points = points.as_ref()?;
                let first = *points.first()?;
                Some(points.iter().fold((first, first), |(low, high), p| {
                    (
                        std::array::from_fn(|i| low[i].min(p[i])),
                        std::array::from_fn(|i| high[i].max(p[i])),
                    )
                }))
            }),
            NodeKind::Mesh { .. } => definition.mesh_of(id).ok().and_then(|file| {
                let NodeKind::Mesh { scale, .. } =
                    field_values(node.kind(), &definition.expressions, si)
                else {
                    return None;
                };
                let scale = match scale {
                    None => 1.0,
                    Some(scale) => scale.constant()?,
                } * si(Quantity::Length);
                let (low, high) = file.mesh.0.bounds();
                Some((low.map(|v| v * scale), high.map(|v| v * scale)))
            }),
            NodeKind::Board { .. } if crate::data::drawn_board::is_drawn(node.kind()) => {
                self.placer.drawn_extents.get(&id).copied().flatten()
            }
            NodeKind::Board { .. } => definition
                .board_of(id)
                .ok()
                .and_then(|board| crate::data::board::extent(&board)),
            _ => self
                .placer
                .shapes
                .get(&id)
                .and_then(Option::as_ref)
                .and_then(|shape| {
                    let outline = crate::data::shapes::Outline::new(shape, dimension).ok()?;
                    let (low, high) = corners(outline.bounds());
                    let by = self.placer.pushed.get(&id).copied().unwrap_or(0.0);
                    let extent = (low.map(|v| v - by), high.map(|v| v + by));
                    Some(match self.placer.frames.get(&id) {
                        Some(frame) => moved_extent(extent, frame),
                        None => extent,
                    })
                }),
        };
        let children: Vec<Option<Extent>> = definition
            .order
            .children(Some(id), |id| nodes.parent(id))
            .into_iter()
            // A top-level node has left this frame.
            .filter(|&child| {
                nodes
                    .get(child)
                    .is_some_and(|child| child.enabled() && !child.top_level())
            })
            .map(|child| {
                let extent = self.extent(child)?;
                let map = self.local(child)?;
                Some(moved_extent(extent, &map))
            })
            .collect();
        let contents = match node.kind() {
            NodeKind::Boolean { operation, .. } => {
                let mut operands = children.into_iter();
                let first = operands.next().flatten();
                match operation {
                    crate::data::node::Operation::Subtract => first,
                    crate::data::node::Operation::Union => operands.fold(first, joined),
                    crate::data::node::Operation::Intersect => operands.fold(first, overlapped),
                }
            }
            _ => children.into_iter().fold(None, joined),
        };
        let contents = match field_values(node.kind(), &definition.expressions, si).copying() {
            Some(Some(copying)) => match copying.maps() {
                Ok(maps) => contents.and_then(|extent| {
                    maps.iter()
                        .map(|(_, map)| Some(moved_extent(extent, map)))
                        .fold(None, joined)
                }),
                Err(_) => None,
            },
            Some(None) => None,
            None => contents,
        };
        let extent = joined(own, contents);
        self.extents.insert(id, extent);
        extent
    }
}

fn node_parent(definition: &ProjectDefinition, id: NodeId) -> Option<NodeId> {
    definition.geometry.parent(id)
}

/// A wire's points, its stretches sampled, if constant; whether it runs
/// straight; how many points each entry of its path stands for.
type WirePoints = (Option<Vec<[Real; 3]>>, bool, Vec<usize>);

/// Places the points of elements, excitations and outputs for the model:
/// every anchor and parent resolved into plain coordinates in meters.
pub(crate) struct Placer {
    dimension: Dimension,
    /// Every node's map from its own frame to the world; `None` while a
    /// transform has no constant value or a placement fails.
    maps: BTreeMap<NodeId, Option<Affine>>,
    /// The maps of placed and top-level nodes to their parents' frames (to
    /// the world, top level), for the model.
    pub(crate) locals: BTreeMap<NodeId, Option<Affine>>,
    /// Why a placed node could not be placed.
    pub(crate) failures: BTreeMap<NodeId, String>,
    /// The placed nodes whose placements come back to themselves.
    cycles: BTreeSet<NodeId>,
    /// Every object's shape in meters, or the solid of an extrude or a
    /// revolve, when constant.
    shapes: BTreeMap<NodeId, Option<Shape<Real>>>,
    /// The map from a solid in `shapes` to its node's frame, where that is
    /// no identity: a revolve's mirror.
    frames: BTreeMap<NodeId, Affine>,
    /// The entries' sample counts of shapes and profiles with stretches,
    /// so that features count entries.
    layouts: BTreeMap<NodeId, crate::data::stretches::Layout>,
    /// Every wire's points in its own frame, in meters.
    wires: BTreeMap<NodeId, WirePoints>,
    /// Every board's pads, in its own frame, in meters.
    boards: BTreeMap<NodeId, Result<Vec<Feature>, String>>,
    /// The anchors of drawn boards' copper and vias, in their board's
    /// frame, in meters.
    drawn: BTreeMap<NodeId, Vec<Feature>>,
    /// Drawn boards' boxes, in their frames, in meters.
    drawn_extents: BTreeMap<NodeId, Option<([Real; 3], [Real; 3])>>,
    /// How far offsets and shells move their child's features out along
    /// their normals, m; nested ones add up.
    pushed: BTreeMap<NodeId, Real>,
    /// Every node's bounds in its own frame, for its bounds anchors.
    extents: BTreeMap<NodeId, Option<Extent>>,
    paths: BTreeMap<NodeId, String>,
}

fn normalized_name(name: &str) -> Vec<String> {
    let mut parts: Vec<String> = name
        .split(crate::data::anchors::MEET)
        .map(|part| part.trim().to_owned())
        .collect();
    parts.sort();
    parts
}

/// The matrix that takes offsets along a frame's `axes` to the world.
fn framed_matrix(map: &Affine, axes: &[[Real; 3]; 3]) -> [[Real; 3]; 3] {
    std::array::from_fn(|i| {
        std::array::from_fn(|a| (0..3).map(|j| map.matrix[i][j] * axes[a][j]).sum())
    })
}

fn value(value: Real) -> ExpressionValue {
    ExpressionValue::Value { value }
}

impl Placer {
    /// A node's placed map, for placed and top-level nodes, and its
    /// bounds, both in project units of length `length` (meters per
    /// unit).
    pub(crate) fn node_frame(
        &self,
        id: NodeId,
        length: Real,
    ) -> (Option<Affine>, Option<crate::data::node::NodeBounds>) {
        let placed = self.locals.get(&id).copied().flatten().map(|map| Affine {
            offset: map.offset.map(|v| v / length),
            ..map
        });
        let bounds = self.extents.get(&id).copied().flatten().map(|(low, high)| {
            crate::data::node::NodeBounds {
                min: low.map(|v| v / length),
                max: high.map(|v| v / length),
            }
        });
        (placed, bounds)
    }

    pub(crate) fn new(definition: &ProjectDefinition, si: &impl Fn(Quantity) -> Real) -> Self {
        let nodes = &definition.geometry;
        let maps = BTreeMap::new();
        let mut shapes = BTreeMap::new();
        let mut frames = BTreeMap::new();
        let mut layouts = BTreeMap::new();
        let mut wires = BTreeMap::new();
        let mut boards = BTreeMap::new();
        let mut drawn = BTreeMap::new();
        let mut drawn_extents = BTreeMap::new();
        let mut paths = BTreeMap::new();
        let mut pushed = BTreeMap::new();
        for id in nodes.ids() {
            let node = nodes.get(id).expect("listed");
            let solid = definition.solid_of(id, si);
            if let Some((_, frame)) = &solid
                && !frame.is_identity()
            {
                frames.insert(id, *frame);
            }
            shapes.insert(id, solid.and_then(|(shape, _)| constant_shape(&shape)));
            let mut by = 0.0;
            let mut at = id;
            while let Some((child, reach)) = definition.wrapped_child(at, si) {
                by += reach;
                at = child;
            }
            if by != 0.0 {
                pushed.insert(id, by);
            }
            if let Some(layout) = definition
                .stored_profile_of(id)
                .and_then(crate::data::stretches::layout)
            {
                layouts.insert(id, layout);
            }
            if let NodeKind::Wire { path, straight, .. } = node.kind() {
                let length = si(Quantity::Length);
                let NodeKind::Wire { path: values, .. } = crate::data::stretches::sampled_kind(
                    node.kind(),
                    field_values(node.kind(), &definition.expressions, si),
                    &definition.expressions,
                    length,
                    crate::expressions::CopyIndex::ZERO,
                ) else {
                    unreachable!("a wire");
                };
                let points: Option<Vec<[Real; 3]>> = values
                    .into_iter()
                    .map(|vertex| {
                        let point = constant_point(&Point {
                            anchor: None,
                            x: vertex.x,
                            y: vertex.y,
                            z: vertex.z,
                        })?;
                        Some([point.x?, point.y?, point.z?])
                    })
                    .collect();
                let counts = crate::data::stretches::counts(path);
                wires.insert(id, (points, *straight, counts));
            }
            if crate::data::drawn_board::is_drawn(node.kind()) {
                match crate::data::drawn_board::evaluate(definition, id, &|q| si(q)) {
                    Ok(board) => {
                        boards.insert(id, Ok(board.pads.clone()));
                        drawn_extents.insert(id, board.extent());
                        drawn.extend(board.features);
                    }
                    Err(error) => {
                        boards.insert(id, Err(error));
                    }
                }
            } else if let NodeKind::Board { .. } = node.kind() {
                let pads = definition
                    .board_of(id)
                    .map(|board| crate::data::board::pad_features(&board));
                boards.insert(id, pads);
            }
            paths.insert(id, nodes.path(id));
        }
        let mut placer = Placer {
            dimension: definition.domain.dimension(),
            maps,
            locals: BTreeMap::new(),
            failures: BTreeMap::new(),
            cycles: BTreeSet::new(),
            shapes,
            frames,
            layouts,
            wires,
            boards,
            drawn,
            drawn_extents,
            pushed,
            extents: BTreeMap::new(),
            paths,
        };
        let si: &dyn Fn(Quantity) -> Real = si;
        let mut resolver = Resolver {
            placer: &placer,
            definition,
            si,
            local: BTreeMap::new(),
            world: BTreeMap::new(),
            extents: BTreeMap::new(),
            stack: Vec::new(),
            failures: BTreeMap::new(),
            cycles: BTreeSet::new(),
        };
        for id in nodes.ids() {
            resolver.world(id);
            resolver.extent(id);
        }
        let Resolver {
            local,
            world,
            extents,
            failures,
            cycles,
            ..
        } = resolver;
        placer.cycles = cycles;
        placer.maps = world;
        placer.extents = extents;
        placer.failures = failures;
        // Only the maps the model cannot work out from transforms alone.
        placer.locals = local
            .into_iter()
            .filter(|(id, _)| {
                nodes
                    .get(*id)
                    .is_some_and(|node| node.place().is_some() || node.top_level())
            })
            .collect();
        placer
    }

    fn id(&self, node: &NodeRef) -> Result<NodeId, String> {
        match node {
            NodeRef::Id(id) if self.paths.contains_key(id) => Ok(*id),
            NodeRef::Path(path) => self
                .paths
                .iter()
                .find(|(_, other)| *other == path)
                .map(|(id, _)| *id)
                .ok_or_else(|| format!("there is no geometry node '{path}'")),
            other => Err(format!("there is no geometry node {other}")),
        }
    }

    fn map(&self, id: NodeId) -> Result<Affine, String> {
        self.maps[&id].ok_or_else(|| {
            format!(
                "'{}' has a transform without a constant value, so it is nowhere yet",
                self.paths[&id]
            )
        })
    }

    fn feature(&self, id: NodeId, at: &str) -> Result<Feature, String> {
        let own = self.own_feature(id, at);
        if own.is_err()
            && is_bounds_name(at, self.dimension)
            && let Some(Some((low, high))) = self.extents.get(&id)
            && let Some(feature) = bounds_feature(*low, *high, self.dimension, at)
        {
            return Ok(feature);
        }
        own
    }

    /// The feature `at` of the node's own shape, points or pads.
    fn own_feature(&self, id: NodeId, at: &str) -> Result<Feature, String> {
        if let Some(features) = self.drawn.get(&id) {
            return features
                .iter()
                .find(|feature| feature.name == at.trim())
                .cloned()
                .ok_or_else(|| format!("'{}' has no '{at}'", self.paths[&id]));
        }
        if let Some(pads) = self.boards.get(&id) {
            return pads
                .as_ref()
                .map_err(Clone::clone)?
                .iter()
                .find(|pad| pad.name == at.trim())
                .cloned()
                .ok_or_else(|| format!("board '{}' has no pad '{at}'", self.paths[&id]));
        }
        if let Some((points, straight, counts)) = self.wires.get(&id) {
            let points = points.as_ref().ok_or_else(|| {
                format!(
                    "the path of wire '{}' has no constant value",
                    self.paths[&id]
                )
            })?;
            return wire_features(points, *straight, counts)
                .into_iter()
                .find(|feature| feature.name == at.trim())
                .ok_or_else(|| format!("'{}' has no '{at}'", self.paths[&id]));
        }
        let shape = self
            .shapes
            .get(&id)
            .and_then(Option::as_ref)
            .ok_or_else(|| {
                format!(
                    "the shape of '{}' has no constant value, or it is no object",
                    self.paths[&id]
                )
            })?;
        let frame = self.frames.get(&id).unwrap_or(&Affine::IDENTITY);
        feature(shape, self.dimension, at, self.layouts.get(&id))
            .map(|feature| pushed(mapped(feature, frame), self.pushed.get(&id)))
            .ok_or_else(|| format!("'{}' has no '{at}'", self.paths[&id]))
    }

    /// A point's frame: the map of the node it is in, and its origin and
    /// axes there, a feature's own when it is anchored to one.
    fn frame(
        &self,
        point: &Point<ExpressionValue>,
        placing: &Placing,
    ) -> Result<Option<(Affine, [Real; 3], [[Real; 3]; 3])>, String> {
        const AXES: [[Real; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        if let Some(anchor) = &point.anchor {
            let id = self.id(&anchor.node)?;
            let (origin, axes) = match &anchor.at {
                Some(at) => {
                    let feature = self.feature(id, at)?;
                    (feature.point, frame_axes(feature.normal, self.dimension))
                }
                None => ([0.0; 3], AXES),
            };
            return Ok(Some((self.map(id)?, origin, axes)));
        }
        match placing.parent() {
            Some(parent) => Ok(Some((self.map(parent)?, [0.0; 3], AXES))),
            None => Ok(None),
        }
    }

    /// The point placed: anchors and parents resolved, with `axes` only.
    /// Left as it is while a coordinate has no constant value, which its
    /// field's issue reports.
    fn place_point(
        &self,
        point: &mut Point<ExpressionValue>,
        placing: &Placing,
        axes: &[Axis],
        whole: &[Axis],
    ) -> Result<(), String> {
        let Some((map, origin, frame)) = self.frame(point, placing)? else {
            return Ok(());
        };
        // A point on a port's face must stay on a face across the same axis.
        if let Some(&normal) = whole.iter().find(|axis| !axes.contains(axis))
            && !keeps_axis(&framed_matrix(&map, &frame), normal, whole)
        {
            return Err(format!(
                "a transform turns it off its face, across {}; only turns by multiples of 90° \
                 keep it there",
                normal.name()
            ));
        }
        let mut offset = [0.0; 3];
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            if let Some(field) = point.get(axis) {
                match field.constant() {
                    Some(v) => offset[i] = v,
                    None => return Ok(()),
                }
            }
        }
        let world = place(&map, origin, &frame, offset);
        *point = Point::new(None, None, None);
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            if axes.contains(&axis) {
                match axis {
                    Axis::X => point.x = Some(value(world[i])),
                    Axis::Y => point.y = Some(value(world[i])),
                    Axis::Z => point.z = Some(value(world[i])),
                }
            }
        }
        Ok(())
    }

    /// Places `spots`, reporting what cannot be placed.
    pub(crate) fn place(
        &self,
        target: IssueTarget,
        label: &str,
        placing: &Placing,
        spots: Vec<Spot<'_, ExpressionValue>>,
        issues: &mut Vec<ModelIssue>,
    ) {
        let whole = self.dimension.axes().to_vec();
        let mut issue = |path: &str, message: String| {
            issues.push(ModelIssue {
                target,
                field: Some(path.to_owned()),
                code: IssueCode::Unplaceable,
                message: format!("{label}: {path}: {message}"),
            });
        };
        for spot in spots {
            match spot {
                Spot::Point { path, point, axes } => {
                    if let Err(message) = self.place_point(point, placing, &axes, &whole) {
                        issue(&path, message);
                    }
                }
                Spot::Region { path, region, axes } => {
                    let mut turned = false;
                    let mut framed = false;
                    for corner in [&region.min, &region.max] {
                        match self.frame(corner, placing) {
                            Ok(Some((map, _, axes))) => {
                                framed = true;
                                turned |= !keeps_axes(&framed_matrix(&map, &axes), &whole);
                            }
                            Ok(None) => {}
                            Err(message) => {
                                issue(&path, message);
                                turned = true;
                            }
                        }
                    }
                    if turned {
                        issue(
                            &path,
                            "a transform turns this box off the axes, as the grid needs it; only \
                             turns by multiples of 90° keep a box a box"
                                .into(),
                        );
                        continue;
                    }
                    let mut failed = false;
                    for corner in [&mut region.min, &mut region.max] {
                        if let Err(message) = self.place_point(corner, placing, &axes, &whole) {
                            issue(&path, message);
                            failed = true;
                        }
                    }
                    // A turn or mirror may swap the corners along an axis.
                    if framed && !failed {
                        for axis in Axis::ALL {
                            let low = region.min.get(axis).and_then(ExpressionValue::constant);
                            let high = region.max.get(axis).and_then(ExpressionValue::constant);
                            if let (Some(low), Some(high)) = (low, high)
                                && low > high
                            {
                                let (min, max) = (&mut region.min, &mut region.max);
                                match axis {
                                    Axis::X => std::mem::swap(&mut min.x, &mut max.x),
                                    Axis::Y => std::mem::swap(&mut min.y, &mut max.y),
                                    Axis::Z => std::mem::swap(&mut min.z, &mut max.z),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Where a gap's ends lie, when it spans one: from the middle of the
    /// overlap on the first face to the second.
    pub(crate) fn gap(
        &self,
        placing: &Placing,
        ends: Option<(&Point<ExpressionValue>, Option<&Point<ExpressionValue>>)>,
    ) -> Option<Result<Ends, String>> {
        if !placing.gap {
            return None;
        }
        let (position, Some(end)) = ends? else {
            return Some(Err("a gap needs a position and an end".into()));
        };
        let face = |point: &Point<ExpressionValue>| -> Result<Flat, String> {
            let anchor = point
                .anchor
                .as_ref()
                .ok_or("a gap's ends anchor flat faces")?;
            let id = self.id(&anchor.node)?;
            let at = anchor
                .at
                .as_deref()
                .ok_or("a gap's ends anchor flat faces")?;
            let feature = self.feature(id, at)?;
            let face = feature
                .face
                .ok_or_else(|| format!("'{at}' of '{}' is not a flat face", self.paths[&id]))?;
            Ok(face.mapped(&self.map(id)?))
        };
        Some(face(position).and_then(|first| {
            let second = face(end)?;
            gap(&first, &second)
        }))
    }

    /// Writes a gap's ends into the points, in the axes of the dimension.
    pub(crate) fn set_ends(
        &self,
        (from, to): Ends,
        position: &mut Point<ExpressionValue>,
        end: &mut Point<ExpressionValue>,
    ) {
        for (point, world) in [(position, from), (end, to)] {
            *point = Point::new(None, None, None);
            for (i, axis) in Axis::ALL.into_iter().enumerate() {
                if self.dimension.has(axis) {
                    match axis {
                        Axis::X => point.x = Some(value(world[i])),
                        Axis::Y => point.y = Some(value(world[i])),
                        Axis::Z => point.z = Some(value(world[i])),
                    }
                }
            }
        }
    }

    /// The nodes out of the model: disabled, inside a disabled one, or
    /// left out by `left_out` (with what is inside them).
    pub(crate) fn gone(definition: &ProjectDefinition, left_out: &[NodeId]) -> BTreeSet<NodeId> {
        let nodes = &definition.geometry;
        nodes
            .ids()
            .into_iter()
            .filter(|&id| {
                nodes.ancestors(Some(id)).iter().any(|&above| {
                    left_out.contains(&above)
                        || nodes.get(above).is_some_and(|node| !node.enabled())
                })
            })
            .collect()
    }
}

/// What the model places: its points and the ends a gap may set.
pub(crate) trait Placeable {
    fn spots(&mut self, dimension: Dimension) -> Vec<Spot<'_, ExpressionValue>>;

    fn ends(
        &mut self,
    ) -> Option<(
        &mut Point<ExpressionValue>,
        Option<&mut Point<ExpressionValue>>,
    )>;
}

impl Placeable for ExcitationKind<ExpressionValue> {
    fn spots(&mut self, dimension: Dimension) -> Vec<Spot<'_, ExpressionValue>> {
        ExcitationKind::spots(self, dimension)
    }

    fn ends(
        &mut self,
    ) -> Option<(
        &mut Point<ExpressionValue>,
        Option<&mut Point<ExpressionValue>>,
    )> {
        self.ends_mut()
    }
}

impl Placeable for OutputKind<ExpressionValue> {
    fn spots(&mut self, dimension: Dimension) -> Vec<Spot<'_, ExpressionValue>> {
        OutputKind::spots(self, dimension)
    }

    fn ends(
        &mut self,
    ) -> Option<(
        &mut Point<ExpressionValue>,
        Option<&mut Point<ExpressionValue>>,
    )> {
        self.ends_mut()
    }
}

impl Placeable for ModelElement {
    fn spots(&mut self, dimension: Dimension) -> Vec<Spot<'_, ExpressionValue>> {
        let axes = dimension.axes().to_vec();
        let mut spots = vec![Spot::Point {
            path: "position".into(),
            point: &mut self.position,
            axes: axes.clone(),
        }];
        if let Some(end) = &mut self.end {
            spots.push(Spot::Point {
                path: "end".into(),
                point: end,
                axes: axes.clone(),
            });
        }
        for (k, port) in self.ports.iter_mut().enumerate() {
            spots.push(Spot::Point {
                path: format!("ports.{k}.position"),
                point: &mut port.position,
                axes: axes.clone(),
            });
            spots.push(Spot::Point {
                path: format!("ports.{k}.end"),
                point: &mut port.end,
                axes: axes.clone(),
            });
        }
        spots
    }

    fn ends(
        &mut self,
    ) -> Option<(
        &mut Point<ExpressionValue>,
        Option<&mut Point<ExpressionValue>>,
    )> {
        Some((&mut self.position, self.end.as_mut()))
    }
}

impl Placer {
    /// Places what `item` gives: a gap's ends where its faces meet, every
    /// other point by its anchor or parent.
    pub(crate) fn place_all(
        &self,
        target: IssueTarget,
        label: &str,
        placing: &Placing,
        item: &mut impl Placeable,
        issues: &mut Vec<ModelIssue>,
    ) {
        let gap = self.gap(
            placing,
            item.ends()
                .map(|(position, end)| (&*position, end.map(|end| &*end))),
        );
        self.place(target, label, placing, item.spots(self.dimension), issues);
        match gap {
            Some(Ok(ends)) => {
                if let Some((position, Some(end))) = item.ends() {
                    self.set_ends(ends, position, end);
                }
            }
            Some(Err(message)) => issues.push(ModelIssue {
                target,
                field: Some("gap".into()),
                code: IssueCode::Unplaceable,
                message: format!("{label}: the gap: {message}"),
            }),
            None => {}
        }
    }
}

/// A point a node offers as an anchor, where it is now.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AnchorPoint {
    /// The feature's name, as `at` takes it; absent for the node's origin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// Where it is, in the project's length unit, after every transform.
    pub point: Point<Real>,
    /// Its frame's w, out of it: a unit vector after every transform.
    pub normal: Point<Real>,
    /// Its frame's u, across w; v is w × u.
    pub u: Point<Real>,
    /// Whether it is the center of a flat face, which a gap can span to.
    pub flat: bool,
}

impl ProjectDefinition {
    /// Checks a placement from a request and stores its target by id.
    pub(crate) fn check_place(&self, place: &mut Place) -> Result<(), ProjectError> {
        self.check_anchor(&mut place.on, "place.on")
    }

    /// Refuses placements on what moves with the node, its own features
    /// that don't exist, and chains of placements that come back.
    pub(crate) fn check_placements(&self) -> Result<(), ProjectError> {
        let nodes = &self.geometry;
        let placed: Vec<(NodeId, Place)> = nodes
            .iter()
            .filter_map(|(id, node)| Some((id, node.place()?.clone())))
            .collect();
        if placed.is_empty() {
            return Ok(());
        }
        for (id, place) in &placed {
            let target = nodes.resolve(&place.on.node).map_err(|_| {
                invalid(format!(
                    "'{}', place.on: there is no geometry node {}",
                    nodes.path(*id),
                    place.on.node
                ))
            })?;
            let moves = target == *id
                || nodes.ancestors(Some(target)).contains(id)
                || nodes.ancestors(Some(*id)).contains(&target);
            if moves {
                return Err(invalid(format!(
                    "'{}', place.on: '{}' is the node, is in it or holds it, so it moves with \
                     the node: a placement cycle",
                    nodes.path(*id),
                    nodes.path(target)
                )));
            }
            if let Some(by) = &place.by {
                let mut own = Anchor {
                    node: NodeRef::Id(*id),
                    at: Some(by.clone()),
                };
                self.check_anchor(&mut own, &format!("'{}', place.by", nodes.path(*id)))?;
            }
        }
        let units = self.units;
        let si = |quantity| units.si_factor(quantity);
        let placer = Placer::new(self, &si);
        if let Some(id) = placer.cycles.first() {
            return Err(invalid(format!(
                "'{}': {}, a placement cycle",
                nodes.path(*id),
                placer.failures[id]
            )));
        }
        Ok(())
    }

    /// The nodes placed on a node in `subtree` from outside it.
    pub(crate) fn placed_on(&self, subtree: &BTreeSet<NodeId>) -> Vec<String> {
        self.geometry
            .iter()
            .filter(|(id, node)| {
                !subtree.contains(id)
                    && node.place().is_some_and(|place| {
                        matches!(place.on.node, NodeRef::Id(target) if subtree.contains(&target))
                    })
            })
            .map(|(id, node)| format!("{} '{}'", node.kind().name(), self.geometry.path(id)))
            .collect()
    }

    /// The node's origin and its shape's features, where they are now;
    /// `None` where a transform or the shape has no constant value.
    pub fn anchor_points(&self, id: NodeId) -> Result<Vec<AnchorPoint>, ProjectError> {
        self.geometry
            .get(id)
            .ok_or(ProjectError::NodeNotFound(id))?;
        let units = self.units;
        let si = |quantity| units.si_factor(quantity);
        let placer = Placer::new(self, &si);
        let Ok(map) = placer.map(id) else {
            return Ok(Vec::new());
        };
        let length = si(Quantity::Length);
        let dimension = self.domain.dimension();
        let point = |world: [Real; 3]| {
            let value = |axis: Axis, i: usize| dimension.has(axis).then(|| world[i] / length);
            Point::new(value(Axis::X, 0), value(Axis::Y, 1), value(Axis::Z, 2))
        };
        // A direction as the API gives it: unit, in the project's axes.
        let direction = |d: [Real; 3]| {
            let d = crate::data::anchors::mapped_normal(
                &Affine {
                    offset: [0.0; 3],
                    ..map
                },
                d,
            )
            .unwrap_or(d);
            let value = |axis: Axis, i: usize| dimension.has(axis).then_some(d[i]);
            Point::new(value(Axis::X, 0), value(Axis::Y, 1), value(Axis::Z, 2))
        };
        let anchor = |at: Option<String>, feature: &Feature| {
            let [u, _, w] = frame_axes(feature.normal, dimension);
            // u lies in the face, so it moves as a direction along it does.
            let along = map.apply(u);
            let origin = map.apply([0.0; 3]);
            let u: [Real; 3] = std::array::from_fn(|i| along[i] - origin[i]);
            let norm = (0..3)
                .map(|i| u[i] * u[i])
                .sum::<Real>()
                .sqrt()
                .max(Real::MIN_POSITIVE);
            let value = |axis: Axis, i: usize| dimension.has(axis).then_some(u[i] / norm);
            AnchorPoint {
                at,
                point: point(map.apply(feature.point)),
                normal: direction(w),
                u: Point::new(value(Axis::X, 0), value(Axis::Y, 1), value(Axis::Z, 2)),
                flat: feature.face.is_some(),
            }
        };
        let mut points = vec![anchor(None, &Feature::at("", [0.0; 3]))];
        let mut own = Vec::new();
        if let Some((Some(wire), straight, counts)) = placer.wires.get(&id) {
            own.extend(wire_features(wire, *straight, counts));
        }
        if let Some(Ok(pads)) = placer.boards.get(&id) {
            // The pads at their copper, not every layer they drop to.
            own.extend(pads.iter().filter(|pad| !pad.name.contains('@')).cloned());
        }
        if let Some(Some(shape)) = placer.shapes.get(&id) {
            let frame = placer.frames.get(&id).unwrap_or(&Affine::IDENTITY);
            own.extend(
                crate::data::anchors::named_features(shape, dimension, placer.layouts.get(&id))
                    .into_iter()
                    .map(|feature| pushed(mapped(feature, frame), placer.pushed.get(&id))),
            );
        }
        // Then the bounds' anchors the node's own names leave free.
        if let Some(Some((low, high))) = placer.extents.get(&id) {
            let names: Vec<Vec<String>> = own.iter().map(|f| normalized_name(&f.name)).collect();
            own.extend(
                crate::data::anchors::bounds_features(*low, *high, dimension)
                    .into_iter()
                    .filter(|feature| !names.contains(&normalized_name(&feature.name))),
            );
        }
        points.extend(
            own.iter()
                .map(|feature| anchor(Some(feature.name.clone()), feature)),
        );
        Ok(points)
    }
}

/// Moves placed `spots` by a copy's `map`, in world coordinates: points by
/// any map; points on a port's face, and boxes, only by maps that keep the
/// axes, as turns by multiples of 90° and mirrors do. A spot whose
/// coordinates have no constant value stays, which its field's issue
/// reports. Returns the first spot that cannot move, with why.
pub(crate) fn move_spots(
    spots: Vec<Spot<'_, ExpressionValue>>,
    map: &Affine,
    dimension: Dimension,
) -> Result<(), (String, String)> {
    let whole = dimension.axes().to_vec();
    let moved = |point: &mut Point<ExpressionValue>, axes: &[Axis]| {
        let mut at = [0.0; 3];
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            if let Some(field) = point.get(axis) {
                match field.constant() {
                    Some(v) => at[i] = v,
                    None => return,
                }
            }
        }
        let world = map.apply(at);
        for (i, axis) in Axis::ALL.into_iter().enumerate() {
            if axes.contains(&axis) {
                let field = Some(value(world[i]));
                match axis {
                    Axis::X => point.x = field,
                    Axis::Y => point.y = field,
                    Axis::Z => point.z = field,
                }
            }
        }
    };
    for spot in spots {
        match spot {
            Spot::Point { path, point, axes } => {
                if let Some(&normal) = whole.iter().find(|axis| !axes.contains(axis))
                    && !keeps_axis(&map.matrix, normal, &whole)
                {
                    return Err((
                        path,
                        format!(
                            "a copy turns it off its face, across {}; only turns by multiples \
                             of 90° and mirrors keep it there",
                            normal.name()
                        ),
                    ));
                }
                moved(point, &axes);
            }
            Spot::Region { path, region, axes } => {
                if !keeps_axes(&map.matrix, &whole) {
                    return Err((
                        path,
                        "a copy turns this box off the axes, as the grid needs it; only turns \
                         by multiples of 90° and mirrors keep a box a box"
                            .into(),
                    ));
                }
                moved(&mut region.min, &axes);
                moved(&mut region.max, &axes);
                for axis in Axis::ALL {
                    let low = region.min.get(axis).and_then(ExpressionValue::constant);
                    let high = region.max.get(axis).and_then(ExpressionValue::constant);
                    if let (Some(low), Some(high)) = (low, high)
                        && low > high
                    {
                        let (min, max) = (&mut region.min, &mut region.max);
                        match axis {
                            Axis::X => std::mem::swap(&mut min.x, &mut max.x),
                            Axis::Y => std::mem::swap(&mut min.y, &mut max.y),
                            Axis::Z => std::mem::swap(&mut min.z, &mut max.z),
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// An excitation moved into a copy by `map`: its spots, a 2D port's
/// stretch, and a waveguide port's face, which a mirror across it takes to
/// the opposite face. Polarization angles stay, as they do under a
/// parent's transform.
pub(crate) fn move_excitation(
    kind: &mut ExcitationKind<ExpressionValue>,
    map: &Affine,
    dimension: Dimension,
) -> Result<(), (String, String)> {
    if let ExcitationKind::WaveguidePort { face, region, .. } = kind {
        let normal = face.axis();
        if !keeps_axis(&map.matrix, normal, dimension.axes()) {
            return Err((
                "face".into(),
                format!(
                    "a copy turns the port off {}; only turns by multiples of 90° and mirrors \
                     that keep its axis keep it on a face",
                    face.name()
                ),
            ));
        }
        let n = normal as usize;
        if map.matrix[n][n] < 0.0 {
            *face = face.opposite();
        }
        if let Some(crate::data::excitation::PortRegion::Span(span)) = region {
            let along = face
                .tangents()
                .into_iter()
                .find(|&axis| dimension.has(axis))
                .expect("a 2D face has a tangent in the plane");
            let a = along as usize;
            let mut ends = Vec::new();
            for end in [&span.start, &span.end] {
                let Some(v) = end.constant() else {
                    return Ok(());
                };
                let mut at = [0.0; 3];
                at[a] = v;
                ends.push(map.apply(at)[a]);
            }
            span.start = value(ends[0].min(ends[1]));
            span.end = value(ends[0].max(ends[1]));
        }
    }
    move_spots(kind.spots(dimension), map, dimension)
}
