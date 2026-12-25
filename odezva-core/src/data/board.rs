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
        part_model::{spice_diode_parameters, spice_pairs},
    },
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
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

/// What a board's disabled children leave out of the model: layers by
/// name, and nets by layer and net, the vias' under [`VIAS`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LeaveOut {
    pub layers: BTreeSet<String>,
    pub nets: BTreeSet<(String, String)>,
}

/// The name a board's vias go by, as a layer of [`LeaveOut`] and as their
/// node.
pub const VIAS: &str = "vias";

/// The name of a board's parts node.
pub const PARTS: &str = "parts";

/// The prefixes of the tags a board's layers and nets carry.
pub const LAYER_TAG: &str = "layer:";
pub const NET_TAG: &str = "net:";

/// A net's node name: its path separators turned into `∕`; `no net` for
/// copper of none.
pub fn net_node_name(net: &str) -> String {
    let net = net.strip_prefix('/').unwrap_or(net);
    if net.is_empty() {
        "no net".to_owned()
    } else {
        net.replace('/', "∕")
    }
}

/// The layers of a board's stackup, top down, and whether each is copper.
pub fn layer_names(board: &kicad::Board) -> Vec<(String, bool)> {
    board
        .stack
        .iter()
        .map(|layer| match layer {
            Layer::Copper { name, .. } => (name.clone(), true),
            Layer::Dielectric { name, .. } => (name.clone(), false),
        })
        .collect()
}

/// The nets with copper on copper layer `layer`, sorted; `""` for copper
/// of none.
pub fn layer_nets(board: &kicad::Board, layer: &str) -> Vec<String> {
    let mut nets: Vec<String> = board
        .copper
        .iter()
        .filter(|copper| copper.layer == layer)
        .map(|copper| copper.net.clone())
        .collect();
    nets.sort();
    nets.dedup();
    nets
}

/// The nets with plated holes, sorted.
pub fn via_nets(board: &kicad::Board) -> Vec<String> {
    let mut nets: Vec<String> = board.barrels.iter().map(|b| b.net.clone()).collect();
    nets.sort();
    nets.dedup();
    nets
}

/// The board's footprint references, sorted, each once.
pub fn part_references(board: &kicad::Board) -> Vec<String> {
    let mut references: Vec<String> = board
        .footprints
        .iter()
        .map(|footprint| footprint.reference.clone())
        .filter(|reference| !reference.is_empty())
        .collect();
    references.sort_by(|a, b| natural(a).cmp(&natural(b)));
    references.dedup();
    references
}

/// A reference's key for sorting `C2` before `C10`.
fn natural(reference: &str) -> (String, u64, String) {
    let letters: String = reference
        .chars()
        .take_while(|c| !c.is_ascii_digit())
        .collect();
    let rest = &reference[letters.len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let number = digits.parse().unwrap_or(0);
    (letters, number, rest[digits.len()..].to_owned())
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
    /// Each two-pad resistor's, inductor's and capacitor's value:
    /// `pcb_<reference>`.
    pub parts: bool,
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
    /// Its copper layer.
    pub layer: String,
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
    /// Plated holes, as rods of copper between their layers, each with
    /// the layer it starts from, whose copper it is.
    pub barrels: Vec<(String, String, Shape<Real>)>,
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

/// The box around `board`, in its frame, m: its outline across, its
/// copper layers up.
pub fn extent(board: &kicad::Board) -> Option<([Real; 3], [Real; 3])> {
    let heights = copper_heights(board);
    let (low, high) = heights.values().fold(
        (Real::INFINITY, Real::NEG_INFINITY),
        |(low, high), (z, _)| (low.min(*z), high.max(*z)),
    );
    let mut min = [Real::INFINITY, Real::INFINITY, low];
    let mut max = [Real::NEG_INFINITY, Real::NEG_INFINITY, high];
    for vertex in board.outline.first()? {
        for point in std::iter::once(vertex.at).chain(vertex.through) {
            let [x, y] = place(point);
            min = [min[0].min(x), min[1].min(y), min[2]];
            max = [max[0].max(x), max[1].max(y), max[2]];
        }
    }
    (min.iter().zip(&max).all(|(a, b)| a <= b)).then_some((min, max))
}

/// What `board` puts in the model, less what `leave_out` names.
pub fn pieces(board: &kicad::Board, leave_out: &LeaveOut) -> Pieces {
    let kept_layer = |name: &str| !leave_out.layers.contains(name);
    let kept_net = |layer: &str, net: &str| {
        kept_layer(layer) && !leave_out.nets.contains(&(layer.to_owned(), net.to_owned()))
    };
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
        if !kept_net(&copper.layer, &copper.net) {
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
            layer: copper.layer.clone(),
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
        if !kept_net(VIAS, &barrel.net) || from == to || barrel.radius <= 0.0 {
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
            barrel.from.clone(),
            Shape::Cylinder {
                start: point(from.min(to)),
                end: point(from.max(to)),
                radius: barrel.radius * MM,
            },
        ));
    }
    pieces
}

/// A piece of copper's profile; `None` for one of no size.
/// A polygon KiCad fractured, as its zone fills are, back into its loops:
/// a cut into a hole runs along an edge and back along its reverse, so
/// each such pair of edges splits the ring in two.
fn unfractured(ring: Vec<kicad::Vertex>) -> Vec<Vec<kicad::Vertex>> {
    let same = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
    let n = ring.len();
    for i in 0..n {
        let (a, b) = (ring[i].at, ring[(i + 1) % n].at);
        if same(a, b) || ring[i].through.is_some() {
            continue;
        }
        for j in i + 1..n {
            if same(ring[j].at, b) && same(ring[(j + 1) % n].at, a) && ring[j].through.is_none() {
                // Turned to start at the cut: edge 0 goes in, edge k comes back.
                let turned: Vec<_> = ring[i..].iter().chain(&ring[..i]).cloned().collect();
                let k = j - i;
                let inside = turned[1..k].to_vec();
                let outside: Vec<_> = turned[..1]
                    .iter()
                    .chain(&turned[(k + 2).min(n)..])
                    .cloned()
                    .collect();
                let mut loops = unfractured(outside);
                loops.extend(unfractured(inside));
                return loops;
            }
        }
    }
    vec![ring]
}

pub(crate) fn copper_profile(shape: &Copper) -> Option<Shape<Real>> {
    Some(match shape {
        Copper::Polygon { points } if points.len() >= 3 => {
            let mut loops = unfractured(points.clone());
            loops.retain(|ring| ring.len() >= 3);
            let area = |ring: &Vec<kicad::Vertex>| {
                let n = ring.len();
                (0..n)
                    .map(|i| {
                        let (a, b) = (ring[i].at, ring[(i + 1) % n].at);
                        a[0] * b[1] - b[0] * a[1]
                    })
                    .sum::<f64>()
                    .abs()
            };
            let outer =
                (0..loops.len()).max_by(|&a, &b| area(&loops[a]).total_cmp(&area(&loops[b])))?;
            let points = loops.swap_remove(outer);
            Shape::Polygon {
                points: vertices(&points),
                holes: loops.iter().map(|hole| vertices(hole)).collect(),
            }
        }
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
            features.push(Feature::at(name.clone(), [x, y, heights[*top].0]));
            for (layer, &(z, _)) in &heights {
                features.push(Feature::at(format!("{name}@{layer}"), [x, y, z]));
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
    /// Its maker's part number, when the footprint gives one.
    pub part_number: Option<String>,
    /// A diode's parameters from its `Sim.Params`, by the diode element's
    /// field names, in SI; its pads are anode then cathode.
    pub diode: Option<BTreeMap<String, Real>>,
}

/// A footprint of more than two pads that is no two-pad diode: a filter,
/// a balun, a switch, or a connector or an IC, which a part model of its
/// part number can make a multiport block.
#[derive(Debug, Clone, PartialEq)]
pub struct Multipin {
    pub reference: String,
    pub part_number: Option<String>,
    /// Its pads' numbers, each once, in the file's order, with their nets.
    pub pads: Vec<(String, String)>,
}

impl Multipin {
    /// The anchor of its pad `number`.
    pub fn anchor(&self, number: &str) -> String {
        format!("{}.{number}", self.reference)
    }

    /// The pad every port is measured against: `reference`, or else its
    /// first pad on a net whose name holds `GND` that is no port's.
    pub fn reference_pad(&self, reference: Option<&str>, ports: &[String]) -> Option<String> {
        match reference {
            Some(reference) => Some(reference.to_owned()),
            None => self
                .pads
                .iter()
                .find(|(number, net)| {
                    net.to_ascii_uppercase().contains("GND") && !ports.contains(number)
                })
                .map(|(number, _)| number.clone()),
        }
    }
}

/// The board's footprints of more than two pads, but its diodes of two.
pub fn multipins(board: &kicad::Board) -> Vec<Multipin> {
    let mut found = Vec::new();
    for footprint in &board.footprints {
        if footprint.dnp || (kicad::is_diode(footprint) && kicad::diode_pads(footprint).is_ok()) {
            continue;
        }
        let mut pads: Vec<(String, String)> = Vec::new();
        for pad in &footprint.pads {
            if !pad.number.is_empty() && !pads.iter().any(|(number, _)| *number == pad.number) {
                pads.push((pad.number.clone(), pad.net.clone()));
            }
        }
        if pads.len() > 2 {
            found.push(Multipin {
                reference: footprint.reference.clone(),
                part_number: footprint.part_number.clone(),
                pads,
            });
        }
    }
    found
}

/// The board's two-pad R, L and C components and its diodes; the rest, with why, as
/// notes.
pub fn components(board: &kicad::Board) -> (Vec<Component>, Vec<String>) {
    let mut found = Vec::new();
    let mut notes = Vec::new();
    for footprint in &board.footprints {
        if footprint.dnp {
            continue;
        }
        if kicad::is_diode(footprint) {
            let reference = &footprint.reference;
            let [anode, cathode] = match kicad::diode_pads(footprint) {
                Ok(pads) => pads,
                Err(why) => {
                    notes.push(format!("{reference} is a diode, but {why}: left out"));
                    continue;
                }
            };
            let pairs = footprint
                .sim_params
                .as_deref()
                .map(spice_pairs)
                .unwrap_or_default();
            let (parameters, dropped, unread) =
                spice_diode_parameters(pairs.iter().map(|(n, v)| (n.as_str(), v.as_str())));
            if !dropped.is_empty() {
                notes.push(format!(
                    "{reference}: {} {} not modeled, so {} left out",
                    dropped.join(", "),
                    if dropped.len() == 1 { "is" } else { "are" },
                    if dropped.len() == 1 {
                        "it is"
                    } else {
                        "they are"
                    },
                ));
            }
            for pair in unread {
                notes.push(format!("{reference}: '{pair}' doesn't read: left out"));
            }
            found.push(Component {
                reference: reference.clone(),
                kind: 'D',
                value: 0.0,
                pads: [
                    format!("{reference}.{anode}"),
                    format!("{reference}.{cathode}"),
                ],
                part_number: footprint.part_number.clone(),
                diode: Some(parameters),
            });
            continue;
        }
        let numbers: Vec<&str> = footprint
            .pads
            .iter()
            .map(|pad| pad.number.as_str())
            .filter(|number| !number.is_empty())
            .collect();
        let Some((kind, value)) = kicad::component(footprint) else {
            if let Some((kind, text)) = kicad::unread_component(footprint) {
                notes.push(format!(
                    "{}: value '{text}' doesn't read as a{}: left out",
                    footprint.reference,
                    match kind {
                        'R' => " resistance",
                        'L' => "n inductance",
                        _ => " capacitance",
                    }
                ));
            }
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
            part_number: footprint.part_number.clone(),
            diode: None,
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
    /// A drawn board's: the copper, zone, part or via it comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<crate::data::node::NodeId>,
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
    /// A drawn board's: the via or via fence it comes from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<crate::data::node::NodeId>,
}

/// A drawn board's copper paths and anchors as they resolve, for drawing
/// on it, project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawnView {
    /// Each copper path's line, its anchored ends where they sit.
    pub paths: Vec<PathView>,
    /// The anchors of its copper and vias: `start`, `end`, `corner 1`,
    /// `center`, each also dropped to other layers (`start@B.Cu`).
    pub features: Vec<FeatureView>,
    /// What could not be drawn, by node.
    pub issues: Vec<NodeIssueView>,
    /// Copper of two nets that touches or comes closer than the board's
    /// clearance, by node, the worst first.
    pub warnings: Vec<NodeWarningView>,
}

/// A drawn copper path as it resolves, project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathView {
    pub node: crate::data::node::NodeId,
    pub layer: String,
    pub net: String,
    pub points: Vec<[Real; 2]>,
    pub width: Real,
}

/// A drawn node's anchor and where it is, project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeatureView {
    pub node: crate::data::node::NodeId,
    pub name: String,
    pub point: [Real; 3],
}

/// Why a drawn node was left out.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeIssueView {
    pub node: crate::data::node::NodeId,
    pub message: String,
}

/// A short or a gap under the clearance, at where the two come closest,
/// project units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeWarningView {
    pub node: crate::data::node::NodeId,
    pub at: [Real; 2],
    /// Whether the two touch.
    pub short: bool,
    pub message: String,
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
    /// Its maker's part number, when the file gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_number: Option<String>,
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
    /// A drawn board's paths and anchors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<DrawnView>,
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

pub(crate) fn circle(center: [f64; 2], radius: f64) -> Vec<[f64; 2]> {
    (0..32)
        .map(|k| {
            let t = std::f64::consts::TAU * k as f64 / 32.0;
            [center[0] + radius * t.cos(), center[1] + radius * t.sin()]
        })
        .collect()
}

/// A segment of `width` with round ends, as a loop.
pub(crate) fn stadium(a: [f64; 2], b: [f64; 2], width: f64) -> Vec<[f64; 2]> {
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
                node: None,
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
                node: None,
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
                part_number: footprint.part_number.clone(),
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
        drawn: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fractured_fill_comes_back_as_an_outline_and_its_hole() {
        let v = |x: f64, y: f64| kicad::Vertex {
            at: [x, y],
            through: None,
        };
        // A 10 × 10 square with a 2 × 2 hole, cut in from its right side.
        let ring = vec![
            v(0.0, 0.0),
            v(10.0, 0.0),
            v(10.0, 5.0),
            v(6.0, 5.0),
            v(6.0, 4.0),
            v(4.0, 4.0),
            v(4.0, 6.0),
            v(6.0, 6.0),
            v(6.0, 5.0),
            v(10.0, 5.0),
            v(10.0, 10.0),
            v(0.0, 10.0),
        ];
        let Some(Shape::Polygon { points, holes }) =
            copper_profile(&Copper::Polygon { points: ring })
        else {
            panic!("a polygon");
        };
        assert_eq!((points.len(), holes.len()), (5, 1));
        // The hole keeps the point the cut came in at.
        assert_eq!(holes[0].len(), 5);
    }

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
                layers: ["B.Cu".to_owned()].into(),
                nets: [("F.Cu", "GND"), (VIAS, "GND")]
                    .map(|(layer, net)| (layer.to_owned(), net.to_owned()))
                    .into(),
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
