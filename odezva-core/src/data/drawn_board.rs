//! A board drawn in the project: a board node without a file, its layers,
//! nets, copper, vias and parts made by hand
//! ([design](../../../book/src/design/hf-pcb-editor.md)).
//!
//! The board's frame is a KiCad board's: x and y across, z up, its bottom
//! copper at 0. Its layers come top down in the tree's order; copper takes
//! no height of its own. Copper ends, vias and footprints may sit on
//! anchors of the board's own pads, copper and vias, resolved here in the
//! order they need one another.

use crate::{
    Real,
    data::{
        anchors::{Feature, features},
        domain::Dimension,
        field::{Quantity, field_values},
        footprints::{LocalPad, Sides},
        geometry::{Anchor, Point},
        material::MaterialId,
        node::{NodeId, NodeKind, NodeRef},
        object::Shape,
        project::ProjectDefinition,
        shapes::constant_shape,
    },
    expressions::{CopyIndex, engine::ExpressionValue},
};
use std::collections::{BTreeMap, BTreeSet};

/// A built-in two-pad footprint: pads 1 and 2 `pitch` apart along x, pad 1
/// on the left, each `size` across (x, y), mm, as KiCad's chip resistor
/// footprints have them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Package {
    pub name: &'static str,
    pub pitch: Real,
    pub size: [Real; 2],
}

pub const PACKAGES: [Package; 5] = [
    Package {
        name: "0201",
        pitch: 0.64,
        size: [0.46, 0.40],
    },
    Package {
        name: "0402",
        pitch: 1.02,
        size: [0.54, 0.64],
    },
    Package {
        name: "0603",
        pitch: 1.65,
        size: [0.80, 0.95],
    },
    Package {
        name: "0805",
        pitch: 1.825,
        size: [1.025, 1.40],
    },
    Package {
        name: "1206",
        pitch: 2.925,
        size: [1.125, 1.80],
    },
];

/// The built-in footprint `name`.
pub fn package(name: &str) -> Option<&'static Package> {
    PACKAGES.iter().find(|package| package.name == name)
}

/// The names of the built-in footprints, for messages.
pub fn package_names() -> String {
    PACKAGES
        .iter()
        .map(|package| package.name)
        .collect::<Vec<_>>()
        .join(", ")
}

impl Package {
    /// Its pads: number, center and size, mm, before it is placed.
    pub fn pads(&self) -> [(&'static str, [Real; 2], [Real; 2]); 2] {
        let half = self.pitch / 2.0;
        [
            ("1", [-half, 0.0], self.size),
            ("2", [half, 0.0], self.size),
        ]
    }
}

/// A layer of a drawn board, its heights in m.
#[derive(Debug, Clone, PartialEq)]
pub struct Layer {
    pub id: NodeId,
    pub name: String,
    pub copper: bool,
    pub material: MaterialId,
    /// A dielectric's thickness, or a copper layer's when given, m.
    pub thickness: Option<Real>,
    pub bottom: Real,
    pub top: Real,
}

/// Copper on a layer: drawn copper or a part's pad, a plane shape in m.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// The copper node or the part it comes from.
    pub id: NodeId,
    /// The nodes that leave it out when disabled: its net and layer, or
    /// its part and the parts node.
    pub owners: Vec<NodeId>,
    pub name: String,
    pub layer: String,
    pub net: String,
    pub shape: Shape<Real>,
    /// A pad's center, half its size along its axes, and its turn in
    /// radians, for a zone's thermal spokes.
    pub pad: Option<([Real; 2], [Real; 2], Real)>,
}

/// A part placed on the board: its footprint, layer, place (m) and turn
/// (radians).
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedPart {
    pub id: NodeId,
    pub reference: String,
    pub package: String,
    pub layer: String,
    pub at: [Real; 2],
    pub angle: Real,
}

/// A via: a rod between two copper layers with a pad on each, m.
#[derive(Debug, Clone, PartialEq)]
pub struct Hole {
    pub id: NodeId,
    pub owners: Vec<NodeId>,
    pub name: String,
    pub net: String,
    pub from: String,
    pub to: String,
    pub at: [Real; 2],
    pub drill: Real,
    pub size: Real,
}

/// What a drawn board puts in the model and gives anchors, in its frame,
/// m.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    pub outline: Option<Shape<Real>>,
    /// Top down.
    pub layers: Vec<Layer>,
    pub copper: Vec<Piece>,
    pub holes: Vec<Hole>,
    /// The board's own anchors: its pads, `C1.1` at their copper and
    /// `C1.1@B.Cu` dropped to another copper layer.
    pub pads: Vec<Feature>,
    /// The anchors of its copper and vias, by node.
    pub features: BTreeMap<NodeId, Vec<Feature>>,
    /// Its parts where they are.
    pub parts: Vec<PlacedPart>,
    /// What could not be drawn, by node: it is left out.
    pub issues: Vec<(NodeId, String)>,
    /// Copper of two nets that touches or comes closer than the board's
    /// clearance, and copper past the outline, by node.
    pub warnings: Vec<Warning>,
}

/// A short or a gap under the board's clearance, on `node`, at `at` (m)
/// where the two come closest; or copper past the outline, at its farthest.
#[derive(Debug, Clone, PartialEq)]
pub struct Warning {
    pub node: NodeId,
    pub at: [Real; 2],
    /// Whether the two touch.
    pub short: bool,
    /// Whether it is copper past the outline.
    pub past_outline: bool,
    pub message: String,
}

/// The clearance of a drawn board that gives none, m: KiCad's default
/// net class.
pub const DEFAULT_CLEARANCE: Real = 0.2e-3;

impl Drawn {
    /// The height of copper layer `name`, m.
    pub fn copper_z(&self, name: &str) -> Option<Real> {
        self.layers
            .iter()
            .find(|layer| layer.copper && layer.name == name)
            .map(|layer| layer.top)
    }

    /// The box around it: its outline across, its layers up.
    pub fn extent(&self) -> Option<([Real; 3], [Real; 3])> {
        let outline = self.outline.as_ref()?;
        let bounds = crate::data::shapes::Outline::new(outline, Dimension::Three)
            .ok()?
            .bounds();
        let low = self.layers.iter().map(|l| l.bottom).fold(0.0, Real::min);
        let high = self.layers.iter().map(|l| l.top).fold(0.0, Real::max);
        Some((
            [bounds.min.x?, bounds.min.y?, low],
            [bounds.max.x?, bounds.max.y?, high],
        ))
    }
}

/// Whether `node` is a drawn board: a board without a file.
pub fn is_drawn<F>(kind: &NodeKind<F>) -> bool {
    matches!(kind, NodeKind::Board { source: None, .. })
}

/// Whether a node of `kind` may go in one of `parent`'s kind, inside a
/// drawn board; `under_vias` says whether a net parent is in the vias.
pub fn fits<F, G>(
    parent: &NodeKind<F>,
    under_vias: bool,
    kind: &NodeKind<G>,
) -> Result<(), String> {
    let fine = match (parent, kind) {
        (
            NodeKind::Board { .. },
            NodeKind::BoardLayer { .. } | NodeKind::BoardVias | NodeKind::BoardParts,
        ) => true,
        (NodeKind::BoardLayer { copper: true, .. }, NodeKind::BoardNet { .. }) => true,
        (NodeKind::BoardVias, NodeKind::BoardNet { .. }) => true,
        (NodeKind::BoardNet { .. }, NodeKind::Copper { .. } | NodeKind::Zone { .. }) => !under_vias,
        (NodeKind::BoardNet { .. }, NodeKind::Via { .. } | NodeKind::ViaFence { .. }) => under_vias,
        (NodeKind::BoardParts, NodeKind::BoardPart { footprint }) => footprint.is_some(),
        _ => false,
    };
    if fine {
        return Ok(());
    }
    Err(match kind {
        NodeKind::BoardLayer { .. } | NodeKind::BoardVias | NodeKind::BoardParts => {
            format!("a {} goes in a drawn board", kind.name())
        }
        NodeKind::BoardNet { .. } => {
            "a board_net goes in a copper layer or in the board's vias".to_owned()
        }
        NodeKind::Copper { .. } => "copper goes in a net of a copper layer".to_owned(),
        NodeKind::Zone { .. } => "a zone goes in a net of a copper layer".to_owned(),
        NodeKind::Via { .. } => "a via goes in a net of the board's vias".to_owned(),
        NodeKind::ViaFence { .. } => "a via fence goes in a net of the board's vias".to_owned(),
        NodeKind::BoardPart { footprint: None } => {
            "a drawn board's part needs its footprint".to_owned()
        }
        NodeKind::BoardPart { .. } => "a board_part goes in the board's parts".to_owned(),
        _ => format!(
            "a drawn board holds layers, nets, copper, zones, vias and parts, not a {}",
            kind.name()
        ),
    })
}

/// What a node of the board resolves to.
#[derive(Debug, Clone)]
enum Resolved {
    /// A part's pads, and where it is.
    Part {
        pads: Vec<PadOut>,
        placed: PlacedPart,
    },
    /// Copper or a via, with its anchors.
    Drawn(Vec<Feature>),
}

/// A part's pad placed on the board, m.
#[derive(Debug, Clone)]
struct PadOut {
    number: String,
    /// Its center, at its first copper's height.
    center: [Real; 3],
    net: String,
    /// Half its size along its axes, and its turn in radians.
    half: [Real; 2],
    angle: Real,
    /// Its copper by layer.
    copper: Vec<(String, Shape<Real>)>,
    /// A plated hole's drill and the pad's size across, through the board.
    hole: Option<(Real, Real)>,
}

struct Resolver<'a> {
    definition: &'a ProjectDefinition,
    board: NodeId,
    si: &'a dyn Fn(Quantity) -> Real,
    heights: BTreeMap<String, Real>,
    parts: BTreeMap<String, NodeId>,
    done: BTreeMap<NodeId, Result<Resolved, String>>,
    visiting: BTreeSet<NodeId>,
    copper: BTreeMap<NodeId, Shape<Real>>,
    holes: BTreeMap<NodeId, Hole>,
}

impl Resolver<'_> {
    fn path(&self, id: NodeId) -> String {
        self.definition.geometry.path(id)
    }

    fn kind(&self, id: NodeId) -> Option<&NodeKind<crate::data::field::ExprField>> {
        self.definition.geometry.get(id).map(|node| node.kind())
    }

    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.definition.geometry.parent(id)
    }

    fn values<T: crate::data::field::FieldSet<crate::data::field::ExprField> + Clone>(
        &self,
        stored: &T,
    ) -> T::With<ExpressionValue> {
        field_values(stored, &self.definition.expressions, self.si)
    }

    fn resolve(&mut self, id: NodeId) -> Result<Resolved, String> {
        if let Some(done) = self.done.get(&id) {
            return done.clone();
        }
        if !self.visiting.insert(id) {
            return Err(format!(
                "'{}' comes back to itself through its anchors",
                self.path(id)
            ));
        }
        let result = match self.kind(id) {
            Some(NodeKind::BoardPart { .. }) => self.part(id),
            Some(NodeKind::Copper { .. }) => self.copper_of(id),
            Some(NodeKind::Via { .. }) => self.via(id),
            _ => Err(format!("'{}' gives no anchors here", self.path(id))),
        };
        self.visiting.remove(&id);
        self.done.insert(id, result.clone());
        result
    }

    /// The point anchor `anchor` names, moved by `offset` across, m.
    fn anchored(&mut self, anchor: &Anchor, offset: [Real; 2]) -> Result<[Real; 2], String> {
        let target = match &anchor.node {
            NodeRef::Id(id) => *id,
            reference => self
                .definition
                .geometry
                .resolve(reference)
                .map_err(|error| error.to_string())?,
        };
        let at = anchor.at.as_deref().map(str::trim);
        let point = if target == self.board {
            let at = at.ok_or("an anchor on the board names one of its pads, `C1.1`")?;
            let name = at.split('@').next().unwrap_or(at);
            let (reference, number) = name
                .rsplit_once('.')
                .ok_or_else(|| format!("'{at}' names no pad: pads are named `C1.1`"))?;
            let part = *self
                .parts
                .get(reference)
                .ok_or_else(|| format!("the board has no part '{reference}'"))?;
            let Resolved::Part { pads, .. } = self.resolve(part)? else {
                unreachable!("a part")
            };
            pads.iter()
                .find(|pad| pad.number == number)
                .map(|pad| [pad.center[0], pad.center[1]])
                .ok_or_else(|| format!("part '{reference}' has no pad '{number}'"))?
        } else {
            let mut ancestor = Some(target);
            while let Some(id) = ancestor {
                if id == self.board {
                    break;
                }
                ancestor = self.parent(id);
            }
            if ancestor.is_none()
                || !matches!(
                    self.kind(target),
                    Some(NodeKind::Copper { .. } | NodeKind::Via { .. })
                )
            {
                return Err(format!(
                    "'{}' is not this board's copper or via: an anchor in a drawn board \
                     names the board's pads (`C1.1`), or its copper's or vias' features",
                    self.path(target)
                ));
            }
            let Resolved::Drawn(features) = self.resolve(target)? else {
                unreachable!("copper or a via")
            };
            let at = at.unwrap_or("center");
            features
                .iter()
                .find(|feature| feature.name == at)
                .map(|feature| [feature.point[0], feature.point[1]])
                .ok_or_else(|| format!("'{}' has no '{at}'", self.path(target)))?
        };
        Ok([point[0] + offset[0], point[1] + offset[1]])
    }

    /// A point's x and y, m: plain, or on its anchor.
    fn place_point(
        &mut self,
        point: &Point<ExpressionValue>,
        what: &str,
    ) -> Result<[Real; 2], String> {
        let coordinate = |value: &Option<ExpressionValue>, axis: &str| match value {
            None => Ok(0.0),
            Some(value) => value
                .constant()
                .ok_or_else(|| format!("{what}.{axis} has no constant value")),
        };
        let offset = [coordinate(&point.x, "x")?, coordinate(&point.y, "y")?];
        match &point.anchor {
            Some(anchor) => self.anchored(anchor, offset),
            None => Ok(offset),
        }
    }

    fn part(&mut self, id: NodeId) -> Result<Resolved, String> {
        let Some(NodeKind::BoardPart {
            footprint: Some(stored),
        }) = self.kind(id).cloned()
        else {
            return Err(format!("part '{}' has no footprint", self.path(id)));
        };
        let local = self.footprint_pads(&stored.package).ok_or_else(|| {
            let kept = self
                .definition
                .footprints
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            format!(
                "part '{}': there is no footprint '{}'; the built-in ones are {}{}",
                self.path(id),
                stored.package,
                package_names(),
                if kept.is_empty() {
                    String::new()
                } else {
                    format!(", and the project's {}", kept.join(", "))
                }
            )
        })??;
        let z = *self.heights.get(&stored.layer).ok_or_else(|| {
            format!(
                "part '{}' sits on '{}', which is no copper layer of the board",
                self.path(id),
                stored.layer
            )
        })?;
        let NodeKind::BoardPart {
            footprint: Some(values),
        } = self.values(self.kind(id).expect("found"))
        else {
            unreachable!("a part")
        };
        let at = self.place_point(&values.position, "footprint.position")?;
        let angle = match &values.angle {
            None => 0.0,
            Some(angle) => angle
                .constant()
                .ok_or("footprint.angle has no constant value")?
                .to_radians(),
        };
        // The outer copper layers: a part's other side is across the board.
        let mut by_height: Vec<(&String, &Real)> = self.heights.iter().collect();
        by_height.sort_by(|a, b| b.1.total_cmp(a.1));
        let (top, bottom) = (
            by_height[0].0.clone(),
            by_height[by_height.len() - 1].0.clone(),
        );
        let mirrored = by_height.len() > 1 && stored.layer == bottom && stored.layer != top;
        let other = if stored.layer == top { &bottom } else { &top };
        let pads = local
            .iter()
            .map(|pad| {
                let pad = pad.placed(mirrored, angle, at);
                let layers: Vec<String> = match pad.sides {
                    Sides::Own => vec![stored.layer.clone()],
                    Sides::Other => vec![other.clone()],
                    Sides::All => by_height.iter().map(|(name, _)| (*name).clone()).collect(),
                };
                let first_z = self.heights[&layers[0]];
                PadOut {
                    number: pad.number.clone(),
                    center: [
                        pad.center[0],
                        pad.center[1],
                        if pad.sides == Sides::All { z } else { first_z },
                    ],
                    net: stored.pads.get(&pad.number).cloned().unwrap_or_default(),
                    half: pad.half,
                    angle: pad.angle,
                    copper: layers
                        .iter()
                        .flat_map(|layer| {
                            pad.shapes
                                .iter()
                                .map(move |shape| (layer.clone(), shape.clone()))
                        })
                        .collect(),
                    hole: pad
                        .drill
                        .map(|drill| (drill, 2.0 * pad.half[0].max(pad.half[1]))),
                }
            })
            .collect();
        Ok(Resolved::Part {
            pads,
            placed: PlacedPart {
                id,
                reference: self
                    .definition
                    .geometry
                    .get(id)
                    .expect("found")
                    .name()
                    .to_owned(),
                package: stored.package.clone(),
                layer: stored.layer.clone(),
                at,
                angle,
            },
        })
    }

    /// The pads of footprint `name`: a built-in chip size's, or those of
    /// the project's footprint file of that name; `None` for neither.
    fn footprint_pads(&self, name: &str) -> Option<Result<Vec<LocalPad>, String>> {
        if let Some(package) = package(name) {
            let mm = 1e-3;
            return Some(Ok(package
                .pads()
                .iter()
                .map(|(number, center, size)| {
                    LocalPad::rectangle(number, center.map(|v| v * mm), size.map(|v| v * mm))
                })
                .collect()));
        }
        let file = self.definition.footprints.get(name)?;
        Some(
            crate::data::footprints::read(&file.content.0)
                .map(|read| read.1.iter().map(LocalPad::of).collect())
                .map_err(|error| format!("footprint '{name}' ({}): {error}", file.file_name)),
        )
    }

    /// The net and layer node of copper or a via `id`, and their names.
    fn owners(&self, id: NodeId) -> Option<(NodeId, String, NodeId, String)> {
        let net = self.parent(id)?;
        let NodeKind::BoardNet { net: name } = self.kind(net)? else {
            return None;
        };
        let layer = self.parent(net)?;
        let layer_name = self.definition.geometry.get(layer)?.name().to_owned();
        Some((net, name.clone(), layer, layer_name))
    }

    fn copper_of(&mut self, id: NodeId) -> Result<Resolved, String> {
        let Some(NodeKind::Copper { shape, start, end }) = self.kind(id).cloned() else {
            unreachable!("copper")
        };
        let (_, _, _, layer) = self
            .owners(id)
            .ok_or_else(|| format!("copper '{}' is in no net of a layer", self.path(id)))?;
        let z = *self.heights.get(&layer).ok_or_else(|| {
            format!(
                "copper '{}' is in '{layer}', which is no copper layer",
                self.path(id)
            )
        })?;
        let length = (self.si)(Quantity::Length);
        let values = crate::data::stretches::sampled(
            &shape,
            self.values(&shape),
            &self.definition.expressions,
            length,
            CopyIndex::ZERO,
        );
        let mut resolved = constant_shape(&values).ok_or_else(|| {
            format!(
                "the shape of copper '{}' has no constant value",
                self.path(id)
            )
        })?;
        for (anchor, first) in [(start, true), (end, false)] {
            let Some(anchor) = anchor else { continue };
            let Shape::Path { points, .. } = &mut resolved else {
                return Err(format!(
                    "copper '{}': only a path's ends take `start` and `end`",
                    self.path(id)
                ));
            };
            let vertex = if first {
                points.first_mut()
            } else {
                points.last_mut()
            }
            .expect("a path has points");
            let offset = [vertex.x.unwrap_or(0.0), vertex.y.unwrap_or(0.0)];
            let [x, y] = self
                .anchored(&anchor, offset)
                .map_err(|error| format!("copper '{}': {error}", self.path(id)))?;
            vertex.x = Some(x);
            vertex.y = Some(y);
        }
        let own: Vec<Feature> = features(&resolved, Dimension::Three)
            .into_iter()
            .map(|feature| Feature {
                point: [feature.point[0], feature.point[1], z],
                ..feature
            })
            .collect();
        // Each also dropped to every other copper layer: `start@B.Cu`.
        let mut lifted = own.clone();
        for feature in &own {
            for (layer, &height) in &self.heights {
                if height != z {
                    lifted.push(Feature::at(
                        format!("{}@{layer}", feature.name),
                        [feature.point[0], feature.point[1], height],
                    ));
                }
            }
        }
        self.copper.insert(id, resolved);
        Ok(Resolved::Drawn(lifted))
    }

    fn via(&mut self, id: NodeId) -> Result<Resolved, String> {
        let stored = self.kind(id).cloned().expect("found");
        let NodeKind::Via { from, to, .. } = &stored else {
            unreachable!("a via")
        };
        let (_, net, _, _) = self
            .owners(id)
            .ok_or_else(|| format!("via '{}' is in no net of the board's vias", self.path(id)))?;
        let z = |layer: &str| {
            self.heights.get(layer).copied().ok_or_else(|| {
                format!(
                    "via '{}' names '{layer}', which is no copper layer of the board",
                    self.path(id)
                )
            })
        };
        let (bottom, top) = {
            let (a, b) = (z(from)?, z(to)?);
            (a.min(b), a.max(b))
        };
        if bottom == top {
            return Err(format!(
                "via '{}' goes from a layer to itself",
                self.path(id)
            ));
        }
        let NodeKind::Via {
            position,
            drill,
            size,
            ..
        } = self.values(&stored)
        else {
            unreachable!("a via")
        };
        let at = self
            .place_point(&position, "position")
            .map_err(|error| format!("via '{}': {error}", self.path(id)))?;
        let (Some(drill), Some(size)) = (drill.constant(), size.constant()) else {
            return Err(format!(
                "via '{}': its drill or size has no constant value",
                self.path(id)
            ));
        };
        if size <= drill {
            return Err(format!(
                "via '{}': its pad must be wider than its drill",
                self.path(id)
            ));
        }
        let hole = Hole {
            id,
            owners: Vec::new(),
            name: self
                .definition
                .geometry
                .get(id)
                .expect("found")
                .name()
                .to_owned(),
            net,
            from: from.clone(),
            to: to.clone(),
            at,
            drill,
            size,
        };
        self.holes.insert(id, hole);
        let up = |z: Real| [at[0], at[1], z];
        Ok(Resolved::Drawn(vec![
            Feature::at("center", up((bottom + top) / 2.0)),
            Feature {
                normal: Some([0.0, 0.0, -1.0]),
                ..Feature::at("start", up(bottom))
            },
            Feature {
                normal: Some([0.0, 0.0, 1.0]),
                ..Feature::at("end", up(top))
            },
        ]))
    }
}

impl Resolver<'_> {
    fn name(&self, id: NodeId) -> String {
        self.definition
            .geometry
            .get(id)
            .expect("found")
            .name()
            .to_owned()
    }

    /// Whether every node `owners` names is enabled: a disabled piece is
    /// nothing a zone or a fence keeps clear of.
    fn kept(&self, owners: &[NodeId]) -> bool {
        owners.iter().all(|&id| {
            self.definition
                .geometry
                .get(id)
                .is_some_and(|node| node.enabled())
        })
    }

    /// A length field's constant value, m.
    fn length(&self, value: &ExpressionValue, field: &str, id: NodeId) -> Result<Real, String> {
        value
            .constant()
            .ok_or_else(|| format!("'{}': its {field} has no constant value", self.path(id)))
    }

    /// The copper layers from `from` to `to`, both in, with their heights.
    fn span(&self, from: &str, to: &str, id: NodeId) -> Result<(Real, Real), String> {
        let z = |layer: &str| {
            self.heights.get(layer).copied().ok_or_else(|| {
                format!(
                    "'{}' names '{layer}', which is no copper layer of the board",
                    self.path(id)
                )
            })
        };
        let (a, b) = (z(from)?, z(to)?);
        if a == b {
            return Err(format!("'{}' goes from a layer to itself", self.path(id)));
        }
        Ok((a.min(b), a.max(b)))
    }

    /// Fence `id`'s vias: where its rows put them, but for those whose
    /// pad comes within its clearance of other nets' copper or vias on
    /// the layers they cross.
    fn fence(&mut self, id: NodeId, drawn: &Drawn) -> Result<Vec<Hole>, String> {
        let stored = self.kind(id).cloned().expect("found");
        let (_, net, _, _) = self.owners(id).ok_or_else(|| {
            format!(
                "via fence '{}' is in no net of the board's vias",
                self.path(id)
            )
        })?;
        let NodeKind::ViaFence {
            along,
            pitch,
            offset,
            rows,
            drill,
            size,
            from,
            to,
            clearance,
        } = self.values(&stored)
        else {
            unreachable!("a via fence")
        };
        let (bottom, top) = self.span(&from, &to, id)?;
        let [pitch, offset, drill, size] = [
            (&pitch, "pitch"),
            (&offset, "offset"),
            (&drill, "drill"),
            (&size, "size"),
        ]
        .map(|(value, field)| self.length(value, field, id));
        let (pitch, offset, drill, size) = (pitch?, offset?, drill?, size?);
        let clearance = match &clearance {
            Some(value) => self.length(value, "clearance", id)?,
            None => 0.0,
        };
        if size <= drill {
            return Err(format!(
                "via fence '{}': its pads must be wider than their drill",
                self.path(id)
            ));
        }
        let target = match &along {
            NodeRef::Id(target) => *target,
            reference => self.definition.geometry.resolve(reference).map_err(|_| {
                format!(
                    "via fence '{}': there is no node {reference}",
                    self.path(id)
                )
            })?,
        };
        let line = drawn
            .copper
            .iter()
            .find(|piece| piece.id == target && piece.pad.is_none())
            .and_then(|piece| crate::data::drawn_fill::centerline(&piece.shape))
            .ok_or_else(|| {
                format!(
                    "via fence '{}': '{}' is no copper path of this board",
                    self.path(id),
                    self.path(target)
                )
            })?;
        let crossed: BTreeSet<&str> = self
            .heights
            .iter()
            .filter(|(_, z)| **z >= bottom && **z <= top)
            .map(|(name, _)| name.as_str())
            .collect();
        let others: Vec<crate::data::regions::Area> = drawn
            .copper
            .iter()
            .filter(|piece| piece.net != net && crossed.contains(piece.layer.as_str()))
            .filter(|piece| self.kept(&piece.owners))
            .flat_map(|piece| crate::data::drawn_fill::areas_of(&piece.shape))
            .collect();
        let crosses = |hole: &Hole| {
            let (a, b) = (self.heights[&hole.from], self.heights[&hole.to]);
            a.min(b) <= top && a.max(b) >= bottom
        };
        let name = self.name(id);
        let points = crate::data::drawn_fill::fence_points(&line, pitch, offset, rows);
        let reach = size / 2.0 + clearance;
        let board: Vec<crate::data::regions::Area> = drawn
            .outline
            .iter()
            .flat_map(crate::data::drawn_fill::areas_of)
            .collect();
        let holes: Vec<Hole> = points
            .into_iter()
            .filter(|&p| {
                // Its pad on the board, whole.
                board
                    .iter()
                    .any(|area| crate::data::drawn_fill::inside_by(area, p, size / 2.0))
                    && others
                        .iter()
                        .all(|area| crate::data::drawn_fill::distance(area, p) >= reach)
                    && drawn
                        .holes
                        .iter()
                        .filter(|h| h.net != net && crosses(h) && self.kept(&h.owners))
                        .all(|h| (h.at[0] - p[0]).hypot(h.at[1] - p[1]) >= reach + h.size / 2.0)
            })
            .enumerate()
            .map(|(k, at)| Hole {
                id,
                owners: Vec::new(),
                name: format!("{name} {}", k + 1),
                net: net.clone(),
                from: from.clone(),
                to: to.clone(),
                at,
                drill,
                size,
            })
            .collect();
        if holes.is_empty() {
            return Err(format!(
                "via fence '{}' places no via: its rows come too near other nets' copper, \
                 or its line is too short",
                self.path(id)
            ));
        }
        Ok(holes)
    }

    /// Zone `id`'s fill, as polygons with holes on its layer.
    fn zone(&mut self, id: NodeId, drawn: &Drawn) -> Result<Vec<Piece>, String> {
        use crate::data::{
            drawn_fill::{areas_of, fill, grown_areas, polygon, spokes},
            node::ZoneConnect,
            regions::{Area, circle},
        };
        let stored = self.kind(id).cloned().expect("found");
        let (_, net, _, layer) = self
            .owners(id)
            .ok_or_else(|| format!("zone '{}' is in no net of a layer", self.path(id)))?;
        let z = *self.heights.get(&layer).ok_or_else(|| {
            format!(
                "zone '{}' is in '{layer}', which is no copper layer",
                self.path(id)
            )
        })?;
        let values = self.values(&stored);
        let NodeKind::Zone {
            outline,
            clearance,
            connect,
            spoke_width,
            thermal_gap,
            min_width,
        } = &values
        else {
            unreachable!("a zone")
        };
        let clearance = self.length(clearance, "clearance", id)?;
        let optional = |value: &Option<ExpressionValue>, field: &str| {
            value
                .as_ref()
                .map(|value| self.length(value, field, id))
                .transpose()
        };
        let spoke_width = optional(spoke_width, "spoke_width")?;
        let gap = optional(thermal_gap, "thermal_gap")?.unwrap_or(clearance);
        let min_width = optional(min_width, "min_width")?;
        let board: Vec<Area> = drawn.outline.iter().flat_map(areas_of).collect();
        let region = match outline {
            None => board.clone(),
            Some(_) => {
                let NodeKind::Zone {
                    outline: Some(shape),
                    ..
                } = &stored
                else {
                    unreachable!("a zone with an outline")
                };
                let length = (self.si)(Quantity::Length);
                let sampled = crate::data::stretches::sampled(
                    shape,
                    self.values(shape),
                    &self.definition.expressions,
                    length,
                    CopyIndex::ZERO,
                );
                let shape = constant_shape(&sampled).ok_or_else(|| {
                    format!(
                        "the outline of zone '{}' has no constant value",
                        self.path(id)
                    )
                })?;
                areas_of(&shape)
            }
        };
        let mut blocked = Vec::new();
        let mut keep_out = Vec::new();
        let mut bars = Vec::new();
        for piece in drawn
            .copper
            .iter()
            .filter(|piece| piece.layer == layer && self.kept(&piece.owners))
        {
            if piece.net != net || piece.net.is_empty() {
                blocked.extend(grown_areas(&piece.shape, clearance));
                continue;
            }
            match (connect, piece.pad) {
                (ZoneConnect::Solid, _) => {}
                (ZoneConnect::None, _) => keep_out.extend(grown_areas(&piece.shape, clearance)),
                (ZoneConnect::Thermal, Some((center, half, angle))) => {
                    keep_out.extend(grown_areas(&piece.shape, gap));
                    let width = spoke_width.expect("checked");
                    bars.extend(spokes(center, half, angle, width, gap + width));
                }
                (ZoneConnect::Thermal, None) => {}
            }
        }
        for hole in drawn.holes.iter().filter(|hole| self.kept(&hole.owners)) {
            let (a, b) = (self.heights[&hole.from], self.heights[&hole.to]);
            if z < a.min(b) || z > a.max(b) {
                continue;
            }
            let radius = hole.size / 2.0;
            if hole.net != net || hole.net.is_empty() {
                blocked.push(Area::of(circle(hole.at, radius + clearance)));
                continue;
            }
            match connect {
                ZoneConnect::Solid => {}
                ZoneConnect::None => keep_out.push(Area::of(circle(hole.at, radius + clearance))),
                ZoneConnect::Thermal => {
                    keep_out.push(Area::of(circle(hole.at, radius + gap)));
                    let width = spoke_width.expect("checked");
                    bars.extend(spokes(hole.at, [radius; 2], 0.0, width, gap + width));
                }
            }
        }
        keep_out.extend(blocked.iter().cloned());
        let areas = fill(&region, &board, &keep_out, &bars, &blocked, min_width);
        let name = self.name(id);
        let net_name = self
            .parent(id)
            .and_then(|net| self.definition.geometry.get(net))
            .map(|node| node.name().to_owned())
            .unwrap_or_default();
        Ok(areas
            .iter()
            .enumerate()
            .map(|(k, area)| Piece {
                id,
                owners: Vec::new(),
                name: if areas.len() == 1 {
                    format!("{layer}/{net_name}/{name}")
                } else {
                    format!("{layer}/{net_name}/{name} {}", k + 1)
                },
                layer: layer.clone(),
                net: net.clone(),
                shape: polygon(area),
                pad: None,
            })
            .collect())
    }
}

/// Drawn board `id`'s layers, copper, vias and anchors, in m; `Err` when
/// it is no drawn board, or its outline or layers have no value.
pub fn evaluate(
    definition: &ProjectDefinition,
    id: NodeId,
    si: &dyn Fn(Quantity) -> Real,
) -> Result<Drawn, String> {
    let nodes = &definition.geometry;
    let node = nodes
        .get(id)
        .ok_or_else(|| format!("there is no node {id}"))?;
    let path = nodes.path(id);
    let NodeKind::Board {
        source: None,
        outline: Some(stored),
        ..
    } = node.kind()
    else {
        return Err(format!("'{path}' is no drawn board"));
    };
    let length = si(Quantity::Length);
    let clearance = match field_values(node.kind(), &definition.expressions, si) {
        NodeKind::Board {
            clearance: Some(value),
            ..
        } => value
            .constant()
            .filter(|v| *v >= 0.0)
            .ok_or_else(|| format!("the clearance of board '{path}' has no value of 0 or more"))?,
        _ => DEFAULT_CLEARANCE,
    };
    let outline = constant_shape(&crate::data::stretches::sampled(
        stored,
        field_values(stored, &definition.expressions, si),
        &definition.expressions,
        length,
        CopyIndex::ZERO,
    ))
    .ok_or_else(|| format!("the outline of board '{path}' has no constant value"))?;

    // Its layers, top down: copper takes no height.
    let mut layers = Vec::new();
    for child in definition.children(Some(id)) {
        let node = nodes.get(child).expect("listed");
        let NodeKind::BoardLayer {
            material,
            copper,
            thickness,
        } = node.kind()
        else {
            continue;
        };
        let value = match thickness {
            None => None,
            Some(_) => {
                let NodeKind::BoardLayer {
                    thickness: Some(value),
                    ..
                } = field_values(node.kind(), &definition.expressions, si)
                else {
                    unreachable!("a layer with a thickness")
                };
                Some(value.constant().filter(|v| *v > 0.0).ok_or_else(|| {
                    format!(
                        "the thickness of layer '{}' has no positive value",
                        nodes.path(child)
                    )
                })?)
            }
        };
        if !copper && value.is_none() {
            return Err(format!(
                "dielectric layer '{}' needs its thickness",
                nodes.path(child)
            ));
        }
        layers.push(Layer {
            id: child,
            name: node.name().to_owned(),
            copper: *copper,
            material: *material,
            thickness: value,
            bottom: 0.0,
            top: 0.0,
        });
    }
    if let Some(pair) = layers
        .windows(2)
        .find(|pair| pair[0].copper && pair[1].copper)
    {
        return Err(format!(
            "copper layers '{}' and '{}' of board '{path}' touch: put a dielectric layer between them",
            pair[0].name, pair[1].name
        ));
    }
    let total: Real = layers
        .iter()
        .filter(|layer| !layer.copper)
        .filter_map(|layer| layer.thickness)
        .sum();
    let mut z = total;
    for layer in &mut layers {
        layer.top = z;
        if !layer.copper {
            z -= layer.thickness.unwrap_or(0.0);
        }
        layer.bottom = z;
    }
    let heights: BTreeMap<String, Real> = layers
        .iter()
        .filter(|layer| layer.copper)
        .map(|layer| (layer.name.clone(), layer.top))
        .collect();

    // Every part, copper and via, each with what holds it.
    let mut parts = BTreeMap::new();
    let mut part_ids = Vec::new();
    let mut drawn = Vec::new();
    for child in definition.children(Some(id)) {
        match nodes.get(child).expect("listed").kind() {
            NodeKind::BoardParts => {
                for part in definition.children(Some(child)) {
                    let node = nodes.get(part).expect("listed");
                    if let NodeKind::BoardPart { .. } = node.kind() {
                        parts.insert(node.name().to_owned(), part);
                        part_ids.push((part, vec![part, child]));
                    }
                }
            }
            NodeKind::BoardLayer { .. } | NodeKind::BoardVias => {
                for net in definition.children(Some(child)) {
                    for item in definition.children(Some(net)) {
                        drawn.push((item, vec![item, net, child]));
                    }
                }
            }
            _ => {}
        }
    }
    let mut resolver = Resolver {
        definition,
        board: id,
        si,
        heights,
        parts,
        done: BTreeMap::new(),
        visiting: BTreeSet::new(),
        copper: BTreeMap::new(),
        holes: BTreeMap::new(),
    };
    let mut result = Drawn {
        outline: Some(outline),
        ..Drawn::default()
    };
    for (part, owners) in &part_ids {
        match resolver.resolve(*part) {
            Ok(Resolved::Part { pads, placed }) => {
                result.parts.push(placed);
                let reference = nodes.get(*part).expect("listed").name();
                let mut by_height: Vec<(&String, &Real)> = resolver.heights.iter().collect();
                by_height.sort_by(|a, b| b.1.total_cmp(a.1));
                for pad in pads {
                    let name = format!("{reference}.{}", pad.number);
                    // Pads of one number share it; the first is its anchor.
                    if !result.pads.iter().any(|feature| feature.name == name) {
                        result.pads.push(Feature::at(name.clone(), pad.center));
                        for (other, &z) in &resolver.heights {
                            result.pads.push(Feature::at(
                                format!("{name}@{other}"),
                                [pad.center[0], pad.center[1], z],
                            ));
                        }
                    }
                    for (layer, shape) in pad.copper {
                        result.copper.push(Piece {
                            id: *part,
                            owners: owners.clone(),
                            name: format!("{name} pad"),
                            layer,
                            net: pad.net.clone(),
                            shape,
                            pad: Some(([pad.center[0], pad.center[1]], pad.half, pad.angle)),
                        });
                    }
                    if let Some((drill, size)) = pad.hole {
                        result.holes.push(Hole {
                            id: *part,
                            owners: owners.clone(),
                            name: format!("{name} hole"),
                            net: pad.net.clone(),
                            from: by_height[0].0.clone(),
                            to: by_height[by_height.len() - 1].0.clone(),
                            at: [pad.center[0], pad.center[1]],
                            drill,
                            size,
                        });
                    }
                }
            }
            Ok(Resolved::Drawn(_)) => unreachable!("a part"),
            Err(message) => result.issues.push((*part, message)),
        }
    }
    let (later, drawn): (Vec<_>, Vec<_>) = drawn.into_iter().partition(|(item, _)| {
        matches!(
            nodes.get(*item).map(|node| node.kind()),
            Some(NodeKind::Zone { .. } | NodeKind::ViaFence { .. })
        )
    });
    for (item, owners) in &drawn {
        match resolver.resolve(*item) {
            Ok(Resolved::Drawn(features)) => {
                result.features.insert(*item, features);
            }
            Ok(Resolved::Part { .. }) => unreachable!("copper or a via"),
            Err(message) => result.issues.push((*item, message)),
        }
        if let Some(shape) = resolver.copper.remove(item) {
            let (_, net, _, layer) = resolver.owners(*item).expect("resolved copper has owners");
            result.copper.push(Piece {
                id: *item,
                owners: owners.clone(),
                name: format!(
                    "{layer}/{}/{}",
                    nodes.get(owners[1]).expect("listed").name(),
                    nodes.get(*item).expect("listed").name()
                ),
                layer,
                net,
                shape,
                pad: None,
            });
        }
        if let Some(mut hole) = resolver.holes.remove(item) {
            hole.owners = owners.clone();
            result.holes.push(hole);
        }
    }
    result.layers = layers;
    // Fences keep clear of what is drawn, and zones of all of it, a zone
    // of the zones before it.
    for (item, owners) in later.iter().filter(|(item, _)| {
        matches!(
            nodes.get(*item).map(|node| node.kind()),
            Some(NodeKind::ViaFence { .. })
        )
    }) {
        match resolver.fence(*item, &result) {
            Ok(holes) => result.holes.extend(holes.into_iter().map(|mut hole| {
                hole.owners = owners.clone();
                hole
            })),
            Err(message) => result.issues.push((*item, message)),
        }
    }
    for (item, owners) in later.iter().filter(|(item, _)| {
        matches!(
            nodes.get(*item).map(|node| node.kind()),
            Some(NodeKind::Zone { .. })
        )
    }) {
        match resolver.zone(*item, &result) {
            Ok(pieces) => result.copper.extend(pieces.into_iter().map(|mut piece| {
                piece.owners = owners.clone();
                piece
            })),
            Err(message) => result.issues.push((*item, message)),
        }
    }
    let unit = (definition.units.length.symbol(), length);
    result.warnings = clearance_warnings(&result, &resolver, clearance, unit);
    Ok(result)
}

/// Copper of two nets on one layer that touches (a short) or comes closer
/// than `clearance` (m): pieces, pads and the vias' pads on the layers they
/// cross, each pair once, on its first one's node. A zone's fill and a
/// fence's vias keep their own clearance, so only their shorts count.
fn clearance_warnings(
    drawn: &Drawn,
    resolver: &Resolver,
    clearance: Real,
    (unit, length): (&str, Real),
) -> Vec<Warning> {
    use crate::data::{
        drawn_fill::areas_of,
        regions::{Area, circle},
    };
    struct Item<'a> {
        node: NodeId,
        label: String,
        net: &'a str,
        layer: &'a str,
        areas: Vec<Area>,
        bounds: [Real; 4],
        made: bool,
    }
    let nodes = &resolver.definition.geometry;
    let kind = |id: NodeId| nodes.get(id).map(|node| node.kind());
    let bounds = |areas: &[Area]| {
        areas.iter().flat_map(|area| area.edges()).fold(
            [
                Real::INFINITY,
                Real::INFINITY,
                Real::NEG_INFINITY,
                Real::NEG_INFINITY,
            ],
            |b, [p, _]| {
                [
                    b[0].min(p[0]),
                    b[1].min(p[1]),
                    b[2].max(p[0]),
                    b[3].max(p[1]),
                ]
            },
        )
    };
    let mut items = Vec::new();
    for piece in drawn.copper.iter().filter(|p| resolver.kept(&p.owners)) {
        let areas = areas_of(&piece.shape);
        let label = match kind(piece.id) {
            Some(NodeKind::BoardPart { .. }) => {
                format!("pad {}", piece.name.trim_end_matches(" pad"))
            }
            _ => format!("'{}'", nodes.path(piece.id)),
        };
        items.push(Item {
            node: piece.id,
            label,
            net: &piece.net,
            layer: &piece.layer,
            bounds: bounds(&areas),
            areas,
            made: matches!(kind(piece.id), Some(NodeKind::Zone { .. })),
        });
    }
    for hole in drawn.holes.iter().filter(|h| resolver.kept(&h.owners)) {
        let (a, b) = (resolver.heights[&hole.from], resolver.heights[&hole.to]);
        let label = match kind(hole.id) {
            Some(NodeKind::BoardPart { .. }) => {
                format!("pad {}", hole.name.trim_end_matches(" hole"))
            }
            Some(NodeKind::ViaFence { .. }) => {
                format!("via {} of '{}'", hole.name, nodes.path(hole.id))
            }
            _ => format!("'{}'", nodes.path(hole.id)),
        };
        for (layer, z) in &resolver.heights {
            if *z < a.min(b) || *z > a.max(b) {
                continue;
            }
            let areas = vec![Area::of(circle(hole.at, hole.size / 2.0))];
            items.push(Item {
                node: hole.id,
                label: label.clone(),
                net: &hole.net,
                layer,
                bounds: bounds(&areas),
                areas,
                made: matches!(kind(hole.id), Some(NodeKind::ViaFence { .. })),
            });
        }
    }
    let shown = |value: Real| {
        let value = (value / length * 1e3).round() / 1e3;
        format!("{value} {unit}")
    };
    let net = |name: &str| {
        if name.is_empty() {
            "no net".to_owned()
        } else {
            format!("net {name}")
        }
    };
    // The closest gap of each pair of labels, so that a zone's pieces or a
    // via's layers report it once.
    // The gap, where, and the two items' indexes.
    type Closest = (Real, [Real; 2], usize, usize);
    let mut found: BTreeMap<(String, String), Closest> = BTreeMap::new();
    for (i, a) in items.iter().enumerate() {
        for (j, b) in items.iter().enumerate().skip(i + 1) {
            if a.layer != b.layer || a.net == b.net {
                continue;
            }
            let limit = if a.made || b.made { 0.0 } else { clearance };
            if a.bounds[0] > b.bounds[2] + limit
                || b.bounds[0] > a.bounds[2] + limit
                || a.bounds[1] > b.bounds[3] + limit
                || b.bounds[1] > a.bounds[3] + limit
            {
                continue;
            }
            let Some((gap, at)) = a
                .areas
                .iter()
                .flat_map(|p| b.areas.iter().map(move |q| copper_gap(p, q, limit)))
                .flatten()
                .min_by(|x, y| x.0.total_cmp(&y.0))
            else {
                continue;
            };
            // Fills and fences are made a hair inside their clearance.
            let short = gap <= 1e-9;
            if !short && gap >= limit * (1.0 - 1e-6) {
                continue;
            }
            let (first, second) = if a.made && !b.made { (j, i) } else { (i, j) };
            let key = (items[first].label.clone(), items[second].label.clone());
            match found.get(&key) {
                Some(&(old, ..)) if old <= gap => {}
                _ => {
                    found.insert(key, (gap, at, first, second));
                }
            }
        }
    }
    let mut warnings: Vec<(Real, Warning)> = found
        .into_values()
        .map(|(gap, at, first, second)| {
            let (a, b) = (&items[first], &items[second]);
            let message = if gap <= 1e-9 {
                format!(
                    "{} of {} touches {} of {} on {}: a short{}",
                    a.label,
                    net(a.net),
                    b.label,
                    net(b.net),
                    a.layer,
                    if a.net.is_empty() || b.net.is_empty() {
                        "; give the pad its net"
                    } else {
                        ""
                    }
                )
            } else {
                format!(
                    "{} of {} is {} from {} of {} on {}, under the board's clearance of {}",
                    a.label,
                    net(a.net),
                    shown(gap),
                    b.label,
                    net(b.net),
                    a.layer,
                    shown(clearance)
                )
            };
            (
                gap,
                Warning {
                    node: a.node,
                    at,
                    short: gap <= 1e-9,
                    past_outline: false,
                    message,
                },
            )
        })
        .collect();
    warnings.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut warnings: Vec<Warning> = warnings.into_iter().map(|(_, warning)| warning).collect();
    // Copper past the outline: the milling cuts it off a real board, but a
    // run keeps it. Zones and fences are made inside the board.
    let board: Vec<Area> = drawn.outline.iter().flat_map(areas_of).collect();
    let edges: Vec<[[Real; 2]; 2]> = board.iter().flat_map(|area| area.edges()).collect();
    let past = |p: [Real; 2]| {
        if board.iter().any(|area| area.contains(p)) {
            return 0.0;
        }
        edges
            .iter()
            .map(|&[a, b]| {
                let d = [b[0] - a[0], b[1] - a[1]];
                let t = (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1])
                    / (d[0] * d[0] + d[1] * d[1]).max(Real::MIN_POSITIVE))
                .clamp(0.0, 1.0);
                (p[0] - a[0] - t * d[0]).hypot(p[1] - a[1] - t * d[1])
            })
            .fold(Real::INFINITY, Real::min)
    };
    let mut reported = std::collections::BTreeSet::new();
    for item in items.iter().filter(|item| !item.made && !edges.is_empty()) {
        let Some((far, at)) = item
            .areas
            .iter()
            .flat_map(|area| area.edges())
            .map(|[p, _]| (past(p), p))
            .max_by(|x, y| x.0.total_cmp(&y.0))
        else {
            continue;
        };
        // A hair past counts as on the edge, as a flat end there is.
        if far <= 1e-7 || !reported.insert(item.label.clone()) {
            continue;
        }
        warnings.push(Warning {
            node: item.node,
            at,
            short: false,
            past_outline: true,
            message: format!(
                "{} of {} reaches {} past the board's outline on {}; a made board ends at the outline",
                item.label,
                net(item.net),
                shown(far),
                item.layer
            ),
        });
    }
    warnings
}

/// How far apart two areas are, with where they come closest: 0 where
/// they overlap, touch or their edges cross. `None` when they are farther
/// apart than `limit`, judged edge by edge.
fn copper_gap(
    a: &crate::data::regions::Area,
    b: &crate::data::regions::Area,
    limit: Real,
) -> Option<(Real, [Real; 2])> {
    if let Some([p, _]) = b.edges().next().filter(|[p, _]| a.contains(*p)) {
        return Some((0.0, p));
    }
    if let Some([p, _]) = a.edges().next().filter(|[p, _]| b.contains(*p)) {
        return Some((0.0, p));
    }
    let nearest = |p: [Real; 2], a: [Real; 2], b: [Real; 2]| {
        let d = [b[0] - a[0], b[1] - a[1]];
        let length = d[0] * d[0] + d[1] * d[1];
        let t = if length > 0.0 {
            (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / length).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let foot = [a[0] + t * d[0], a[1] + t * d[1]];
        (
            (p[0] - foot[0]).hypot(p[1] - foot[1]),
            [(p[0] + foot[0]) / 2.0, (p[1] + foot[1]) / 2.0],
        )
    };
    let side = |a: [Real; 2], b: [Real; 2], p: [Real; 2]| {
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let mut best: Option<(Real, [Real; 2])> = None;
    for [p, q] in a.edges() {
        for [r, t] in b.edges() {
            if p[0].min(q[0]) > r[0].max(t[0]) + limit
                || r[0].min(t[0]) > p[0].max(q[0]) + limit
                || p[1].min(q[1]) > r[1].max(t[1]) + limit
                || r[1].min(t[1]) > p[1].max(q[1]) + limit
            {
                continue;
            }
            let (s1, s2) = (side(p, q, r), side(p, q, t));
            let (s3, s4) = (side(r, t, p), side(r, t, q));
            if s1 * s2 < 0.0 && s3 * s4 < 0.0 {
                let k = s1 / (s1 - s2);
                return Some((0.0, [r[0] + k * (t[0] - r[0]), r[1] + k * (t[1] - r[1])]));
            }
            for (point, from, to) in [(p, r, t), (q, r, t), (r, p, q), (t, p, q)] {
                let found = nearest(point, from, to);
                if best.is_none_or(|(gap, _)| found.0 < gap) {
                    best = Some(found);
                }
            }
        }
    }
    best.filter(|(gap, _)| *gap <= limit)
}

/// A plane shape's loops of (x, y), for drawing: a path as one stadium
/// per segment, arcs as short lines.
pub fn loops(shape: &Shape<Real>) -> Vec<Vec<[Real; 2]>> {
    use crate::data::shapes::{Outline, plane_profile};
    let Ok(outline) = plane_profile(
        shape,
        [
            crate::data::geometry::Axis::X,
            crate::data::geometry::Axis::Y,
        ],
        "copper's",
    ) else {
        return Vec::new();
    };
    let at = |center: [Real; 2], axes: [[Real; 2]; 2], q: [Real; 2]| {
        [
            center[0] + axes[0][0] * q[0] + axes[0][1] * q[1],
            center[1] + axes[1][0] * q[0] + axes[1][1] * q[1],
        ]
    };
    let line = |pieces: &[crate::data::contours::Piece]| {
        let mut points: Vec<[Real; 2]> = Vec::new();
        for piece in pieces {
            let mut more = piece.polyline(4);
            if !points.is_empty() {
                more.remove(0);
            }
            points.extend(more);
        }
        points
    };
    match outline {
        Outline::Polygon(points) => vec![points],
        Outline::Ellipse { center, axes } => vec![
            crate::data::board::circle([0.0, 0.0], 1.0)
                .into_iter()
                .map(|q| at(center, axes, q))
                .collect(),
        ],
        Outline::Contour {
            center,
            axes,
            loops,
        } => loops
            .iter()
            .map(|pieces| {
                let mut ring = line(pieces);
                ring.pop();
                ring.into_iter().map(|q| at(center, axes, q)).collect()
            })
            .collect(),
        Outline::Trace {
            center,
            axes,
            pieces,
            half,
            ends,
        } => {
            // Each segment a rectangle, round where segments join, and at
            // the ends when they are round.
            let points = line(&pieces);
            let n = points.len();
            let mut rings: Vec<Vec<[Real; 2]>> = points
                .windows(2)
                .map(|pair| {
                    let (a, b) = (pair[0], pair[1]);
                    let length = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-30);
                    let side = [
                        -(b[1] - a[1]) / length * half,
                        (b[0] - a[0]) / length * half,
                    ];
                    vec![
                        [a[0] + side[0], a[1] + side[1]],
                        [b[0] + side[0], b[1] + side[1]],
                        [b[0] - side[0], b[1] - side[1]],
                        [a[0] - side[0], a[1] - side[1]],
                    ]
                })
                .collect();
            let round = ends == crate::data::object::PathEnds::Round;
            for (k, &point) in points.iter().enumerate() {
                if round || (k > 0 && k + 1 < n) {
                    rings.push(crate::data::board::circle(point, half));
                }
            }
            rings
                .into_iter()
                .map(|ring| ring.into_iter().map(|q| at(center, axes, q)).collect())
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Drawn board `id` as the GUI shows a board, in project units, `length`
/// meters to the unit.
pub fn view(
    definition: &ProjectDefinition,
    id: NodeId,
    drawn: &Drawn,
    length: Real,
) -> crate::data::board::BoardView {
    use crate::data::board::{
        AnchorView, BarrelView, BoardView, CopperView, DrawnView, FeatureView, FootprintView,
        LayerView, NodeIssueView, PathView,
    };
    let unit = |v: Real| v / length;
    let points = |ring: Vec<[Real; 2]>| ring.into_iter().map(|p| p.map(unit)).collect::<Vec<_>>();
    let mut nets: Vec<String> = drawn
        .copper
        .iter()
        .map(|piece| piece.net.clone())
        .chain(drawn.holes.iter().map(|hole| hole.net.clone()))
        .filter(|net| !net.is_empty())
        .collect();
    nets.sort();
    nets.dedup();
    let material = |layer: &Layer| {
        definition
            .materials
            .get(layer.material)
            .map(|material| material.name().to_owned())
    };
    let mut footprints = Vec::new();
    for child in definition.children(Some(id)) {
        if !matches!(
            definition.geometry.get(child).map(|n| n.kind()),
            Some(NodeKind::BoardParts)
        ) {
            continue;
        }
        for part in definition.children(Some(child)) {
            let node = definition.geometry.get(part).expect("listed");
            let NodeKind::BoardPart {
                footprint: Some(footprint),
            } = node.kind()
            else {
                continue;
            };
            let numbers: Vec<String> = match package(&footprint.package) {
                Some(package) => package
                    .pads()
                    .iter()
                    .map(|(n, ..)| (*n).to_owned())
                    .collect(),
                None => definition
                    .footprints
                    .get(&footprint.package)
                    .and_then(|file| crate::data::footprints::read(&file.content.0).ok())
                    .map(|read| crate::data::footprints::pad_numbers(&read.1))
                    .unwrap_or_default(),
            };
            let pads = numbers
                .iter()
                .map(|number| format!("{}.{number}", node.name()))
                .collect();
            footprints.push(FootprintView {
                reference: node.name().to_owned(),
                value: footprint.package.clone(),
                pads,
                component: None,
                part_number: None,
            });
        }
    }
    BoardView {
        file_name: String::new(),
        source: crate::data::board::hash(&format!("{drawn:?}")),
        layers: drawn
            .layers
            .iter()
            .map(|layer| LayerView {
                name: layer.name.clone(),
                copper: layer.copper,
                bottom: unit(layer.bottom),
                top: unit(layer.top),
                epsilon_r: None,
                loss_tangent: None,
                material: (!layer.copper).then(|| material(layer)).flatten(),
                thickness: layer.copper.then(|| layer.thickness.map(unit)).flatten(),
            })
            .collect(),
        nets,
        outline: drawn
            .outline
            .as_ref()
            .map(|outline| loops(outline).into_iter().map(points).collect())
            .unwrap_or_default(),
        copper: drawn
            .copper
            .iter()
            .flat_map(|piece| {
                let z = drawn.copper_z(&piece.layer).unwrap_or(0.0);
                // A fill's holes joined to its outline, as KiCad gives fills.
                let rings = match &piece.shape {
                    Shape::Polygon { holes, .. } if !holes.is_empty() => {
                        crate::data::drawn_fill::areas_of(&piece.shape)
                            .iter()
                            .map(crate::data::regions::fractured)
                            .collect()
                    }
                    shape => loops(shape),
                };
                rings.into_iter().map(move |ring| CopperView {
                    layer: piece.layer.clone(),
                    net: piece.net.clone(),
                    z: unit(z),
                    outline: points(ring),
                    node: Some(piece.id),
                })
            })
            .chain(drawn.holes.iter().flat_map(|hole| {
                [&hole.from, &hole.to].into_iter().filter_map(|layer| {
                    Some(CopperView {
                        layer: layer.clone(),
                        net: hole.net.clone(),
                        z: unit(drawn.copper_z(layer)?),
                        outline: points(crate::data::board::circle(hole.at, hole.size / 2.0)),
                        node: Some(hole.id),
                    })
                })
            }))
            .collect(),
        barrels: drawn
            .holes
            .iter()
            .filter_map(|hole| {
                let (a, b) = (drawn.copper_z(&hole.from)?, drawn.copper_z(&hole.to)?);
                Some(BarrelView {
                    at: hole.at.map(unit),
                    radius: unit(hole.drill / 2.0),
                    bottom: unit(a.min(b)),
                    top: unit(a.max(b)),
                    net: hole.net.clone(),
                    node: Some(hole.id),
                })
            })
            .collect(),
        footprints,
        anchors: drawn
            .pads
            .iter()
            .map(|feature| AnchorView {
                name: feature.name.clone(),
                point: feature.point.map(unit),
            })
            .collect(),
        notes: drawn
            .issues
            .iter()
            .map(|(_, message)| message.clone())
            .collect(),
        drawn: Some(DrawnView {
            paths: drawn
                .copper
                .iter()
                .filter_map(|piece| {
                    let Shape::Path { width, .. } = &piece.shape else {
                        return None;
                    };
                    Some(PathView {
                        node: piece.id,
                        layer: piece.layer.clone(),
                        net: piece.net.clone(),
                        points: points(crate::data::drawn_fill::centerline(&piece.shape)?),
                        width: unit(*width),
                    })
                })
                .collect(),
            features: drawn
                .features
                .iter()
                .flat_map(|(&node, features)| {
                    features.iter().map(move |feature| FeatureView {
                        node,
                        name: feature.name.clone(),
                        point: feature.point.map(unit),
                    })
                })
                .collect(),
            issues: drawn
                .issues
                .iter()
                .map(|(node, message)| NodeIssueView {
                    node: *node,
                    message: message.clone(),
                })
                .collect(),
            warnings: drawn
                .warnings
                .iter()
                .map(|warning| crate::data::board::NodeWarningView {
                    node: warning.node,
                    at: warning.at.map(unit),
                    short: warning.short,
                    message: warning.message.clone(),
                })
                .collect(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_has_its_pads_either_side_of_its_center() {
        let package = package("0402").unwrap();
        let [(one, a, size), (two, b, _)] = package.pads();
        assert_eq!((one, two), ("1", "2"));
        assert_eq!(a, [-0.51, 0.0]);
        assert_eq!(b, [0.51, 0.0]);
        assert_eq!(size, [0.54, 0.64]);
        assert!(package_names().contains("0805"));
    }

    #[test]
    fn a_turned_point_turns_about_its_place() {
        let pad = LocalPad::rectangle("1", [1.0, 0.0], [0.2, 0.2]);
        let p = pad
            .placed(false, std::f64::consts::FRAC_PI_2, [2.0, 3.0])
            .center;
        assert!((p[0] - 2.0).abs() < 1e-12 && (p[1] - 4.0).abs() < 1e-12);
    }
}
