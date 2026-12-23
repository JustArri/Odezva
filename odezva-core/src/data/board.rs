//! KiCad boards in the geometry tree: the file's text kept in the project
//! by its hash, and what a board node puts in the model.
//!
//! A board sits in its node's frame as KiCad draws it, seen from above: x
//! as KiCad's, y KiCad's turned up (KiCad's points down), millimeters,
//! and z from 0 at the bottom copper layer up through the stackup.

use crate::{
    Real,
    data::{
        anchors::Feature,
        geometry::Point,
        kicad::{self, Layer, Shape as Copper},
        object::{Shape, Vertex},
    },
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, OnceLock},
};

/// Meters per millimeter.
pub const MM: Real = 1e-3;

/// A board file's text, shared rather than copied as projects are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardText(pub Arc<str>);

impl Serialize for BoardText {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for BoardText {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(|text| BoardText(text.into()))
    }
}

#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for BoardText {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        String::schema()
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for BoardText {}

/// A board file the project keeps: its name, for people, and its text.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardFile {
    pub name: String,
    pub content: BoardText,
}

/// The project's board files, by [`hash`].
pub type BoardFiles = BTreeMap<String, BoardFile>;

/// A board file's key: its text's 64-bit FNV-1a hash, in hex.
pub fn hash(content: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in content.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// The board in `file`, read once per text.
pub fn read(file: &BoardFile) -> Result<Arc<kicad::Board>, String> {
    type Cache = Mutex<HashMap<String, Arc<kicad::Board>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let key = hash(&file.content.0);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(board) = cache.lock().expect("cache").get(&key) {
        return Ok(board.clone());
    }
    let board = Arc::new(kicad::read(&file.content.0)?);
    let mut cache = cache.lock().expect("cache");
    // Boards are few; one past a handful of re-imports is dropped.
    if cache.len() >= 16 {
        cache.clear();
    }
    cache.insert(key, board.clone());
    Ok(board)
}

/// Layers and nets a board node leaves out of the model, by name.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LeaveOut {
    /// Copper and dielectric layers: `B.Cu`, `dielectric 2`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub nets: Vec<String>,
}

impl LeaveOut {
    pub fn is_empty(&self) -> bool {
        self.layers.is_empty() && self.nets.is_empty()
    }

    /// These and the layers and nets `tags` name, as `layer:B.Cu` and
    /// `net:GND`: what a setup leaving out those tags keeps of a board.
    pub fn with_tags(&self, tags: &[String]) -> LeaveOut {
        let mut leave_out = self.clone();
        for tag in tags {
            if let Some((list, name)) = leave_out.list(tag)
                && !list.iter().any(|known| known == name)
            {
                list.push(name.to_owned());
            }
        }
        leave_out
    }

    /// Leaves out the layer or net `tag` names, or keeps it again; whether
    /// that changed anything.
    pub fn set(&mut self, tag: &str, leave_out: bool) -> bool {
        let Some((list, name)) = self.list(tag) else {
            return false;
        };
        let there = list.iter().any(|known| known == name);
        if leave_out && !there {
            list.push(name.to_owned());
        } else if !leave_out && there {
            list.retain(|known| known != name);
        } else {
            return false;
        }
        true
    }

    fn list<'a>(&mut self, tag: &'a str) -> Option<(&mut Vec<String>, &'a str)> {
        if let Some(name) = tag.strip_prefix(LAYER_TAG) {
            Some((&mut self.layers, name))
        } else {
            tag.strip_prefix(NET_TAG).map(|name| (&mut self.nets, name))
        }
    }
}

/// The prefixes of the tags a board's content carries.
pub const LAYER_TAG: &str = "layer:";
pub const NET_TAG: &str = "net:";

/// The tags a board's content carries, with nothing stored: `layer:` and
/// each layer's name, `net:` and each net's.
pub fn tags(board: &kicad::Board) -> Vec<String> {
    let mut tags: Vec<String> = board
        .stack
        .iter()
        .map(|layer| match layer {
            kicad::Layer::Copper { name, .. } | kicad::Layer::Dielectric { name, .. } => {
                format!("{LAYER_TAG}{name}")
            }
        })
        .collect();
    let mut nets: Vec<&str> = board
        .copper
        .iter()
        .map(|copper| copper.net.as_str())
        .filter(|net| !net.is_empty())
        .collect();
    nets.sort();
    nets.dedup();
    tags.extend(nets.into_iter().map(|net| format!("{NET_TAG}{net}")));
    tags
}

/// What becomes of a board's components.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Components {
    /// Left out: their pads stay, unjoined.
    #[default]
    None,
    /// Two-pad resistors, inductors and capacitors become lumped elements
    /// between their pads' centers, named by their references.
    Lumped,
}

impl Components {
    pub fn is_none(&self) -> bool {
        *self == Components::None
    }
}

/// A KiCad board to import as a new board node.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardImport {
    /// The new node's name.
    pub name: String,
    /// The file's name, for people: `rf.kicad_pcb`.
    pub file_name: String,
    /// The `.kicad_pcb` file's text.
    pub content: String,
    /// The node to put it in, by id or path; absent, the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<crate::data::node::NodeRef>,
    /// Its copper's material; absent, PEC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copper: Option<crate::data::material::MaterialId>,
    #[serde(default, skip_serializing_if = "Components::is_none")]
    pub components: Components,
    /// Which of the file's values become `pcb_` parameters; absent, none.
    #[serde(default)]
    pub parameters: BoardParameters,
}

/// Which of a board file's values an import makes parameters of, so they
/// can be changed or swept. A re-import updates those that still hold a
/// plain number to the file's values and keeps those made expressions of.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BoardParameters {
    /// Each dielectric layer's thickness: `pcb_h_<layer>`.
    pub thickness: bool,
    /// Each copper layer's thickness: `pcb_t_<layer>`.
    pub copper: bool,
    /// Each new dielectric material's εr and tan δ: `pcb_er_<material>`,
    /// `pcb_tand_<material>`.
    pub dielectric: bool,
}

/// A board node's new file, its settings kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardReimport {
    pub file_name: String,
    pub content: String,
    /// Which kinds of `pcb_` parameters the board has from now on: those
    /// asked for are added where missing, the others removed, the board
    /// then of the file's values. Absent, those there stay and follow the
    /// file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<BoardParameters>,
}

/// What an import or re-import did.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardImported {
    pub node: crate::data::node::NodeId,
    /// What the file had that the board leaves out, and why.
    pub notes: Vec<String>,
}

/// A point of KiCad's, mm with y down, in the board's frame, m.
pub fn place(point: [f64; 2]) -> [Real; 2] {
    [point[0] * MM, -point[1] * MM]
}

fn plane_point(point: [f64; 2]) -> Point<Real> {
    let [x, y] = place(point);
    Point {
        anchor: None,
        x: Some(x),
        y: Some(y),
        z: None,
    }
}

fn vertices(points: &[kicad::Vertex]) -> Vec<Vertex<Real>> {
    points
        .iter()
        .map(|v| Vertex {
            through: v.through.map(plane_point),
            ..Vertex::from(plane_point(v.at))
        })
        .collect()
}

/// A sheet a board puts in the model.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    /// `F.Cu/GND/track 3`.
    pub name: String,
    /// Its height, m.
    pub at: Real,
    /// A plane shape in x and y, m.
    pub profile: Shape<Real>,
    /// Its copper's thickness, m, when the stackup gives one.
    pub thickness: Option<Real>,
}

/// What a board puts in the model, in its own frame, m.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pieces {
    /// Each dielectric layer kept, by its name: the outline extruded
    /// through it, less the board's cutouts and bare holes.
    pub dielectrics: Vec<(String, Shape<Real>)>,
    /// Copper, as sheets.
    pub sheets: Vec<Sheet>,
    /// Plated holes, as rods of copper between their layers.
    pub barrels: Vec<(String, Shape<Real>)>,
}

/// The copper layers' heights and thicknesses, m.
fn copper_heights(board: &kicad::Board) -> BTreeMap<String, (Real, Option<Real>)> {
    let heights = board.heights();
    board
        .stack
        .iter()
        .filter_map(|layer| match layer {
            Layer::Copper { name, thickness } => Some((
                name.clone(),
                (heights[name] * MM, thickness.map(|t| t * MM)),
            )),
            Layer::Dielectric { .. } => None,
        })
        .collect()
}

/// What `board` puts in the model, less what `leave_out` names.
pub fn pieces(board: &kicad::Board, leave_out: &LeaveOut) -> Pieces {
    let kept_layer = |name: &str| !leave_out.layers.iter().any(|layer| layer == name);
    let kept_net = |name: &str| !leave_out.nets.iter().any(|net| net == name);
    let heights = copper_heights(board);
    let mut pieces = Pieces::default();

    if let Some((outline, cutouts)) = board.outline.split_first() {
        let mut holes: Vec<Vec<Vertex<Real>>> =
            cutouts.iter().map(|cutout| vertices(cutout)).collect();
        holes.extend(
            board
                .holes
                .iter()
                .map(|&(center, radius)| vertices(&kicad::circle_loop(center, radius))),
        );
        let profile = Shape::Polygon {
            points: vertices(outline),
            holes,
        };
        // Dielectrics from the top down, the bottom copper at 0.
        let mut top: Real = board.heights().values().copied().fold(0.0, f64::max) * MM;
        for layer in &board.stack {
            let Layer::Dielectric {
                name, thickness, ..
            } = layer
            else {
                continue;
            };
            let bottom = top - thickness * MM;
            if kept_layer(name) && *thickness > 0.0 {
                pieces.dielectrics.push((
                    name.clone(),
                    Shape::Extrusion {
                        axis: crate::data::geometry::Axis::Z,
                        from: bottom,
                        to: top,
                        profile: Box::new(profile.clone()),
                        taper: None,
                    },
                ));
            }
            top = bottom;
        }
    }

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for copper in &board.copper {
        let Some(&(at, thickness)) = heights.get(&copper.layer) else {
            continue;
        };
        if !kept_layer(&copper.layer) || !kept_net(&copper.net) {
            continue;
        }
        let Some(profile) = copper_profile(&copper.shape) else {
            continue;
        };
        let net = if copper.net.is_empty() {
            "no net"
        } else {
            &copper.net
        };
        let folder = format!(
            "{}/{}/{}",
            copper.layer,
            net.replace('/', "∕"),
            copper.source
        );
        let count = counts.entry(folder.clone()).or_default();
        *count += 1;
        pieces.sheets.push(Sheet {
            name: format!("{folder} {count}"),
            at,
            profile,
            thickness,
        });
    }

    for barrel in &board.barrels {
        let (Some(&(from, _)), Some(&(to, _))) =
            (heights.get(&barrel.from), heights.get(&barrel.to))
        else {
            continue;
        };
        if !kept_net(&barrel.net) || from == to || barrel.radius <= 0.0 {
            continue;
        }
        let [x, y] = place(barrel.at);
        let point = |z: Real| Point {
            anchor: None,
            x: Some(x),
            y: Some(y),
            z: Some(z),
        };
        pieces.barrels.push((
            format!("{} {} hole", barrel.from, barrel.source),
            Shape::Cylinder {
                start: point(from.min(to)),
                end: point(from.max(to)),
                radius: barrel.radius * MM,
                inner_radius: None,
            },
        ));
    }
    pieces
}

/// A piece of copper's profile; `None` for one of no size.
fn copper_profile(shape: &Copper) -> Option<Shape<Real>> {
    Some(match shape {
        Copper::Polygon { points } if points.len() >= 3 => Shape::Polygon {
            points: vertices(points),
            holes: Vec::new(),
        },
        Copper::Polygon { .. } => return None,
        Copper::Circle { center, radius } if *radius > 0.0 => Shape::Circle {
            center: plane_point(*center),
            radius: radius * MM,
        },
        Copper::Circle { .. } => return None,
        Copper::Track { points, width } if *width > 0.0 => {
            let mut kept: Vec<kicad::Vertex> = Vec::new();
            for &point in points {
                let same = kept.last().is_some_and(|last| {
                    (last.at[0] - point.at[0]).hypot(last.at[1] - point.at[1]) < 1e-6
                });
                if !same {
                    kept.push(point);
                }
            }
            if kept.len() < 2 {
                // A dot: a track of no length is a disk.
                return Some(Shape::Circle {
                    center: plane_point(points[0].at),
                    radius: width / 2.0 * MM,
                });
            }
            Shape::Path {
                points: vertices(&kept),
                width: width * MM,
                ends: Default::default(),
            }
        }
        Copper::Track { .. } => return None,
    })
}

/// A board's pads as anchors, in its frame, m: `J1.1` at the center of
/// its topmost copper, and `J1.1@In1.Cu` that point dropped (or raised)
/// to that copper layer.
pub fn pad_features(board: &kicad::Board) -> Vec<Feature> {
    let heights = copper_heights(board);
    let order = board.copper_layers();
    let mut features = Vec::new();
    for footprint in &board.footprints {
        for pad in &footprint.pads {
            if pad.number.is_empty() {
                continue;
            }
            let Some(top) = order
                .iter()
                .find(|layer| pad.layers.iter().any(|own| own == *layer))
            else {
                continue;
            };
            let [x, y] = place(pad.center);
            let name = format!("{}.{}", footprint.reference, pad.number);
            if features
                .iter()
                .any(|feature: &Feature| feature.name == name)
            {
                continue;
            }
            features.push(Feature {
                name: name.clone(),
                point: [x, y, heights[*top].0],
                face: None,
            });
            for (layer, &(z, _)) in &heights {
                features.push(Feature {
                    name: format!("{name}@{layer}"),
                    point: [x, y, z],
                    face: None,
                });
            }
        }
    }
    features
}

/// A lumped component of a board: its reference, kind (`R`, `L` or `C`),
/// value in SI and its pads' anchor names.
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub reference: String,
    pub kind: char,
    pub value: Real,
    pub pads: [String; 2],
}

/// The board's two-pad R, L and C components; the rest, with why, as
/// notes.
pub fn components(board: &kicad::Board) -> (Vec<Component>, Vec<String>) {
    let mut found = Vec::new();
    let mut notes = Vec::new();
    for footprint in &board.footprints {
        if footprint.dnp {
            continue;
        }
        let numbers: Vec<&str> = footprint
            .pads
            .iter()
            .map(|pad| pad.number.as_str())
            .filter(|number| !number.is_empty())
            .collect();
        let Some((kind, value)) = kicad::component(footprint) else {
            continue;
        };
        if numbers.len() != 2 || numbers[0] == numbers[1] {
            notes.push(format!(
                "{} has {} pads, not two: left out",
                footprint.reference,
                numbers.len()
            ));
            continue;
        }
        found.push(Component {
            reference: footprint.reference.clone(),
            kind,
            value,
            pads: [
                format!("{}.{}", footprint.reference, numbers[0]),
                format!("{}.{}", footprint.reference, numbers[1]),
            ],
        });
    }
    (found, notes)
}

/// A board's layer as the GUI shows it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayerView {
    pub name: String,
    pub copper: bool,
    /// Its bottom and top in the board's frame, project units; equal for
    /// copper.
    pub bottom: Real,
    pub top: Real,
    /// A dielectric's εr and loss tangent, as the stackup gives them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epsilon_r: Option<Real>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss_tangent: Option<Real>,
    /// A dielectric's material as the stackup names it: `FR4`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// A copper layer's thickness, project units, when the stackup gives
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thickness: Option<Real>,
}

/// A piece of copper as the GUI draws it: a loop of (x, y), project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopperView {
    pub layer: String,
    pub net: String,
    pub z: Real,
    pub outline: Vec<[Real; 2]>,
}

/// A plated hole as the GUI draws it, project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarrelView {
    pub at: [Real; 2],
    pub radius: Real,
    pub bottom: Real,
    pub top: Real,
    pub net: String,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FootprintView {
    pub reference: String,
    pub value: String,
    /// Its pads' anchor names: `J1.1`.
    pub pads: Vec<String>,
    /// `R`, `L` or `C` with its value in SI, when it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<(char, Real)>,
}

/// A board as the GUI shows it, in the node's frame and project units:
/// its layers, nets and footprints, and its pieces flattened to outlines
/// with arcs as short lines.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardView {
    pub file_name: String,
    /// Its file's hash: changes with the file.
    pub source: String,
    /// Top first.
    pub layers: Vec<LayerView>,
    pub nets: Vec<String>,
    /// The outline's loops, the largest first, then cutouts.
    pub outline: Vec<Vec<[Real; 2]>>,
    /// All its copper, whatever the node leaves out.
    pub copper: Vec<CopperView>,
    pub barrels: Vec<BarrelView>,
    pub footprints: Vec<FootprintView>,
    /// Its pads' anchors and where they are: `J1.1` and `J1.1@B.Cu`.
    pub anchors: Vec<AnchorView>,
    /// What the file had that the board leaves out, and why.
    pub notes: Vec<String>,
}

/// A board's named point, in the node's frame and project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnchorView {
    pub name: String,
    pub point: [Real; 3],
}

/// The points of an arc from `a` through `b` to `c`, `c` included; the
/// straight line to `c` when they lie on one.
fn arc(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Vec<[f64; 2]> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    let size = (c[0] - a[0])
        .hypot(c[1] - a[1])
        .max((b[0] - a[0]).hypot(b[1] - a[1]));
    if d.abs() < 1e-12 * size * size {
        return vec![c];
    }
    let n2 = |p: [f64; 2]| p[0] * p[0] + p[1] * p[1];
    let center = [
        (n2(a) * (b[1] - c[1]) + n2(b) * (c[1] - a[1]) + n2(c) * (a[1] - b[1])) / d,
        (n2(a) * (c[0] - b[0]) + n2(b) * (a[0] - c[0]) + n2(c) * (b[0] - a[0])) / d,
    ];
    let radius = (a[0] - center[0]).hypot(a[1] - center[1]);
    let angle = |p: [f64; 2]| (p[1] - center[1]).atan2(p[0] - center[0]);
    let turn = std::f64::consts::TAU;
    let (start, through, end) = (angle(a), angle(b), angle(c));
    let ccw = |from: f64, to: f64| (to - from).rem_euclid(turn);
    // Counterclockwise if `b` comes before `c` that way.
    let sweep = if ccw(start, through) <= ccw(start, end) {
        ccw(start, end)
    } else {
        ccw(start, end) - turn
    };
    let steps = ((sweep.abs() / (turn / 48.0)).ceil() as usize).max(2);
    (1..=steps)
        .map(|k| {
            let t = start + sweep * k as f64 / steps as f64;
            if k == steps {
                c
            } else {
                [center[0] + radius * t.cos(), center[1] + radius * t.sin()]
            }
        })
        .collect()
}

/// A loop's or a trace's points with its arcs as short lines.
fn polyline(points: &[kicad::Vertex], closed: bool) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::new();
    let Some(first) = points.first() else {
        return out;
    };
    out.push(first.at);
    for pair in points.windows(2) {
        match pair[1].through {
            Some(through) => out.extend(arc(pair[0].at, through, pair[1].at)),
            None => out.push(pair[1].at),
        }
    }
    if closed && let (Some(last), Some(through)) = (points.last(), first.through) {
        let mut closing = arc(last.at, through, first.at);
        closing.pop();
        out.extend(closing);
    }
    out
}

fn circle(center: [f64; 2], radius: f64) -> Vec<[f64; 2]> {
    (0..32)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / 32.0;
            [center[0] + radius * t.cos(), center[1] + radius * t.sin()]
        })
        .collect()
}

/// A segment of `width` with round ends, as a loop.
fn stadium(a: [f64; 2], b: [f64; 2], width: f64) -> Vec<[f64; 2]> {
    let r = width / 2.0;
    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
    if length < 1e-12 {
        return circle(a, r);
    }
    let along = (b[1] - a[1]).atan2(b[0] - a[0]);
    let half = |center: [f64; 2], from: f64| {
        (0..=8).map(move |k| {
            let t = from + std::f64::consts::PI * k as f64 / 8.0;
            [center[0] + r * t.cos(), center[1] + r * t.sin()]
        })
    };
    let quarter = std::f64::consts::FRAC_PI_2;
    half(b, along - quarter)
        .chain(half(a, along + quarter))
        .collect()
}

/// `board` as the GUI shows it, `length` meters to the project's unit.
pub fn view(file: &BoardFile, board: &kicad::Board, length: Real) -> BoardView {
    let unit = MM / length;
    let to = |p: [f64; 2]| [p[0] * unit, -p[1] * unit];
    let heights = copper_heights(board);
    let mut layers = Vec::new();
    let mut top: Real = board.heights().values().copied().fold(0.0, f64::max) * MM;
    for layer in &board.stack {
        match layer {
            Layer::Copper { name, .. } => layers.push(LayerView {
                name: name.clone(),
                copper: true,
                bottom: heights[name].0 / length,
                top: heights[name].0 / length,
                epsilon_r: None,
                loss_tangent: None,
                material: None,
                thickness: heights[name].1.map(|t| t / length),
            }),
            Layer::Dielectric {
                name,
                thickness,
                epsilon_r,
                loss_tangent,
                material,
            } => {
                let bottom = top - thickness * MM;
                layers.push(LayerView {
                    name: name.clone(),
                    copper: false,
                    bottom: bottom / length,
                    top: top / length,
                    epsilon_r: Some(*epsilon_r),
                    loss_tangent: Some(*loss_tangent),
                    material: Some(material.clone()),
                    thickness: None,
                });
                top = bottom;
            }
        }
    }
    let mut nets: Vec<String> = board
        .copper
        .iter()
        .map(|copper| copper.net.clone())
        .filter(|net| !net.is_empty())
        .collect();
    nets.sort();
    nets.dedup();
    let mut copper = Vec::new();
    for piece in &board.copper {
        let Some(&(z, _)) = heights.get(&piece.layer) else {
            continue;
        };
        let loops: Vec<Vec<[f64; 2]>> = match &piece.shape {
            Copper::Polygon { points } => vec![polyline(points, true)],
            Copper::Circle { center, radius } => vec![circle(*center, *radius)],
            Copper::Track { points, width } => polyline(points, false)
                .windows(2)
                .map(|pair| stadium(pair[0], pair[1], *width))
                .collect(),
        };
        for outline in loops {
            copper.push(CopperView {
                layer: piece.layer.clone(),
                net: piece.net.clone(),
                z: z / length,
                outline: outline.into_iter().map(to).collect(),
            });
        }
    }
    let barrels = board
        .barrels
        .iter()
        .filter_map(|barrel| {
            let (from, to_z) = (heights.get(&barrel.from)?.0, heights.get(&barrel.to)?.0);
            Some(BarrelView {
                at: to(barrel.at),
                radius: barrel.radius * unit,
                bottom: from.min(to_z) / length,
                top: from.max(to_z) / length,
                net: barrel.net.clone(),
            })
        })
        .collect();
    BoardView {
        file_name: file.name.clone(),
        source: hash(&file.content.0),
        layers,
        nets,
        outline: board
            .outline
            .iter()
            .map(|outline| polyline(outline, true).into_iter().map(to).collect())
            .collect(),
        copper,
        barrels,
        footprints: board
            .footprints
            .iter()
            .map(|footprint| FootprintView {
                reference: footprint.reference.clone(),
                value: footprint.value.clone(),
                pads: footprint
                    .pads
                    .iter()
                    .filter(|pad| !pad.number.is_empty())
                    .map(|pad| format!("{}.{}", footprint.reference, pad.number))
                    .collect(),
                component: kicad::component(footprint),
            })
            .collect(),
        anchors: pad_features(board)
            .into_iter()
            .map(|feature| AnchorView {
                name: feature.name,
                point: feature.point.map(|v| v / length),
            })
            .collect(),
        notes: board.notes.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("kicad/sample.kicad_pcb");

    #[test]
    fn the_sample_gives_its_dielectric_copper_and_barrels() {
        let board = kicad::read(SAMPLE).unwrap();
        let pieces = pieces(&board, &LeaveOut::default());
        assert_eq!(pieces.dielectrics.len(), 1);
        let Shape::Extrusion {
            from, to, profile, ..
        } = &pieces.dielectrics[0].1
        else {
            panic!("an extrusion");
        };
        assert!((from - 0.0).abs() < 1e-12 && (to - 1.6e-3).abs() < 1e-12);
        let Shape::Polygon { holes, .. } = profile.as_ref() else {
            panic!("a polygon");
        };
        // The cutout and the bare hole.
        assert_eq!(holes.len(), 2);
        assert_eq!(pieces.barrels.len(), 2);
        let top: Vec<_> = pieces
            .sheets
            .iter()
            .filter(|sheet| sheet.name.starts_with("F.Cu/"))
            .collect();
        assert!(top.iter().all(|sheet| (sheet.at - 1.6e-3).abs() < 1e-12));
        assert!(top.iter().any(|sheet| sheet.name == "F.Cu/∕RF/track 1"));
        assert!((top[0].thickness.unwrap() - 0.035e-3).abs() < 1e-15);

        let without = super::pieces(
            &board,
            &LeaveOut {
                layers: vec!["B.Cu".into()],
                nets: vec!["GND".into()],
            },
        );
        assert!(
            without
                .sheets
                .iter()
                .all(|sheet| sheet.name.starts_with("F.Cu/") && !sheet.name.contains("/GND/"))
        );
        assert_eq!(without.barrels.len(), 1);
    }

    #[test]
    fn pads_anchor_and_components_join_them() {
        let board = kicad::read(SAMPLE).unwrap();
        let features = pad_features(&board);
        let c1 = features.iter().find(|f| f.name == "C1.1").unwrap();
        assert!((c1.point[0] - 0.120).abs() < 1e-12);
        assert!((c1.point[1] + 0.11048).abs() < 1e-12);
        assert!((c1.point[2] - 1.6e-3).abs() < 1e-12);
        let down = features.iter().find(|f| f.name == "J1.1@B.Cu").unwrap();
        assert_eq!(down.point[2], 0.0);
        let (found, _) = components(&board);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].reference, "C1");
        assert_eq!(found[0].pads, ["C1.1".to_owned(), "C1.2".to_owned()]);
    }

    #[test]
    fn arcs_bend_through_their_middle() {
        // A half circle from (1, 0) through (0, 1) to (−1, 0), and back
        // the other way through (0, −1).
        let up = arc([1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]);
        assert!(
            up.iter()
                .all(|p| p[1] >= -1e-12 && (p[0].hypot(p[1]) - 1.0).abs() < 1e-9)
        );
        let down = arc([1.0, 0.0], [0.0, -1.0], [-1.0, 0.0]);
        assert!(down.iter().all(|p| p[1] <= 1e-12));
        assert_eq!(arc([0.0, 0.0], [1.0, 0.0], [2.0, 0.0]), vec![[2.0, 0.0]]);
        let board = kicad::read(SAMPLE).unwrap();
        let file = BoardFile {
            name: "sample.kicad_pcb".into(),
            content: BoardText(SAMPLE.into()),
        };
        let view = view(&file, &board, 1e-3);
        assert_eq!(view.layers.len(), 3);
        assert_eq!(view.nets, ["/RF", "GND"]);
        assert!((view.layers[0].top - 1.6).abs() < 1e-9);
        assert!(view.copper.iter().all(|piece| piece.outline.len() >= 3));
        // Its pads' anchors, in millimeters, for the GUI to place points on.
        let c1 = view.anchors.iter().find(|a| a.name == "C1.1").unwrap();
        assert!((c1.point[0] - 120.0).abs() < 1e-9 && (c1.point[2] - 1.6).abs() < 1e-9);
        assert!(view.anchors.iter().any(|a| a.name == "J1.1@B.Cu"));
    }

    #[test]
    fn hashes_are_fnv1a() {
        assert_eq!(hash(""), "cbf29ce484222325");
        assert_eq!(hash("a"), "af63dc4c8601ec8c");
    }
}
