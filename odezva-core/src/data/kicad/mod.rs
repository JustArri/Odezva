//! Reading KiCad boards (`.kicad_pcb`, KiCad 6 and later): the stackup,
//! the outline, copper by layer and net, vias, pads and footprints. All
//! in KiCad's own frame: millimeters, y down.

pub mod sexpr;

use sexpr::Sexpr;
use std::collections::BTreeMap;

/// The first file format KiCad 6 wrote, with arcs by their middle point.
const FIRST_VERSION: f64 = 20211014.0;
/// How close two ends of the outline's pieces must be to join, in mm.
const JOIN: f64 = 1e-3;
/// A board without a stackup: this thick, of this.
const DEFAULT_THICKNESS: f64 = 1.6;
const FR4: (&str, f64, f64) = ("FR4", 4.5, 0.02);

/// A point of a loop or a trace: the edge from the previous point to it
/// is an arc through `through`, when given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub at: [f64; 2],
    pub through: Option<[f64; 2]>,
}

impl Vertex {
    fn line(at: [f64; 2]) -> Self {
        Self { at, through: None }
    }
}

/// One layer of the stackup, top first.
#[derive(Debug, Clone, PartialEq)]
pub enum Layer {
    Copper {
        name: String,
        /// mm; absent when the stackup does not say.
        thickness: Option<f64>,
    },
    Dielectric {
        name: String,
        thickness: f64,
        material: String,
        epsilon_r: f64,
        loss_tangent: f64,
    },
}

/// A piece of copper on one layer.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A trace of `width` through the points, round at its ends.
    Track {
        points: Vec<Vertex>,
        width: f64,
    },
    Polygon {
        points: Vec<Vertex>,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
    },
}

/// Copper on a layer: what it is, its net and what made it.
#[derive(Debug, Clone, PartialEq)]
pub struct Copper {
    pub layer: String,
    pub net: String,
    /// `track`, `zone`, `pad J1.1`, `via`, `copper` (drawn).
    pub source: String,
    pub shape: Shape,
}

/// A plated hole through the board: a via's barrel or a pad's.
#[derive(Debug, Clone, PartialEq)]
pub struct Barrel {
    pub at: [f64; 2],
    /// The drill's radius, mm.
    pub radius: f64,
    /// The copper layers it runs between, in the stack's order.
    pub from: String,
    pub to: String,
    pub net: String,
    pub source: String,
}

/// A footprint's pad, for components between pads.
#[derive(Debug, Clone, PartialEq)]
pub struct Pad {
    pub number: String,
    pub center: [f64; 2],
    /// Its width and height, mm.
    pub size: [f64; 2],
    pub layers: Vec<String>,
    pub net: String,
}

/// The fields a footprint's part number may be in, first found first.
pub const PART_NUMBER_FIELDS: [&str; 4] = [
    "MPN",
    "Manufacturer Part Number",
    "Manufacturer_Part_Number",
    "PartNumber",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    pub reference: String,
    pub value: String,
    /// Its `Sim.Device`, `Sim.Params` and `Sim.Pins` fields, when it has
    /// them.
    pub sim_device: Option<String>,
    pub sim_params: Option<String>,
    pub sim_pins: Option<String>,
    /// Its maker's part number: its first field of [`PART_NUMBER_FIELDS`]
    /// that isn't empty, else its `Sim.Name`, the model it names in a
    /// SPICE library.
    pub part_number: Option<String>,
    /// Do not place.
    pub dnp: bool,
    pub pads: Vec<Pad>,
}

/// A board as KiCad has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    /// The stackup, top first: copper and dielectrics alternate.
    pub stack: Vec<Layer>,
    /// The outline's loops: the largest first, then cutouts.
    pub outline: Vec<Vec<Vertex>>,
    pub copper: Vec<Copper>,
    pub barrels: Vec<Barrel>,
    /// Holes without plating: center and radius.
    pub holes: Vec<([f64; 2], f64)>,
    pub footprints: Vec<Footprint>,
    /// What was read but not used, for the import's notes.
    pub notes: Vec<String>,
}

impl Board {
    /// The copper layers' names, top first.
    pub fn copper_layers(&self) -> Vec<&str> {
        self.stack
            .iter()
            .filter_map(|layer| match layer {
                Layer::Copper { name, .. } => Some(name.as_str()),
                Layer::Dielectric { .. } => None,
            })
            .collect()
    }

    /// Each copper layer's height above the bottom one, mm: the
    /// dielectrics below it, with copper of no thickness.
    pub fn heights(&self) -> BTreeMap<String, f64> {
        let mut heights = BTreeMap::new();
        let mut z = 0.0;
        for layer in self.stack.iter().rev() {
            match layer {
                Layer::Copper { name, .. } => {
                    heights.insert(name.clone(), z);
                }
                Layer::Dielectric { thickness, .. } => z += thickness,
            }
        }
        heights
    }
}

/// Reads a board from its file's text.
pub fn read(text: &str) -> Result<Board, String> {
    let root = sexpr::parse(text)?;
    if root.head() != Some("kicad_pcb") {
        return Err("not a KiCad board: it does not start with (kicad_pcb".into());
    }
    let version = root.get("version").and_then(|v| v.number(0)).unwrap_or(0.0);
    if version < FIRST_VERSION {
        return Err(format!(
            "a board of file version {version} is older than KiCad 6: open and save it in KiCad 6 or later"
        ));
    }
    let nets: BTreeMap<String, String> = root
        .all("net")
        .filter_map(|net| Some((net.text(0)?.to_owned(), net.text(1)?.to_owned())))
        .collect();
    let net_of = |item: &Sexpr| -> String {
        let Some(net) = item.get("net") else {
            return String::new();
        };
        // KiCad 9 may name the net itself; earlier ones give its number.
        match (net.text(0), net.text(1)) {
            (_, Some(name)) => name.to_owned(),
            (Some(number), None) => nets
                .get(number)
                .cloned()
                .unwrap_or_else(|| number.to_owned()),
            _ => String::new(),
        }
    };

    let mut board = Board {
        stack: stack(&root),
        ..Default::default()
    };
    let copper_layers: Vec<String> = board
        .copper_layers()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let expand = |names: &[&str]| -> Vec<String> {
        let mut out = Vec::new();
        for name in names {
            match *name {
                "*.Cu" => out.extend(copper_layers.iter().cloned()),
                "F&B.Cu" => out.extend(["F.Cu".to_owned(), "B.Cu".to_owned()]),
                other if copper_layers.iter().any(|layer| layer == other) => {
                    out.push(other.to_owned())
                }
                _ => {}
            }
        }
        out.dedup();
        out
    };

    let mut edges: Vec<(Vec<Vertex>, bool)> = Vec::new();
    // Board-level drawings: outline pieces and copper.
    for item in root.args() {
        let Some(head) = item.head() else { continue };
        if let Some(shape) = head.strip_prefix("gr_") {
            let layer = item.get("layer").and_then(|l| l.text(0)).unwrap_or("");
            let Some(piece) = drawing(shape, item, &|p| p) else {
                continue;
            };
            if layer == "Edge.Cuts" {
                edges.push(piece.outline());
            } else if copper_layers.iter().any(|name| name == layer) {
                board.copper.push(Copper {
                    layer: layer.to_owned(),
                    net: net_of(item),
                    source: "copper".into(),
                    shape: piece.copper(),
                });
            }
        }
    }

    for item in root.all("segment") {
        let (Some(start), Some(end)) = (point(item.get("start")), point(item.get("end"))) else {
            continue;
        };
        board.copper.push(Copper {
            layer: layer_of(item),
            net: net_of(item),
            source: "track".into(),
            shape: Shape::Track {
                points: vec![Vertex::line(start), Vertex::line(end)],
                width: item.get("width").and_then(|w| w.number(0)).unwrap_or(0.0),
            },
        });
    }
    for item in root.all("arc") {
        let (Some(start), Some(mid), Some(end)) = (
            point(item.get("start")),
            point(item.get("mid")),
            point(item.get("end")),
        ) else {
            continue;
        };
        board.copper.push(Copper {
            layer: layer_of(item),
            net: net_of(item),
            source: "track".into(),
            shape: Shape::Track {
                points: vec![
                    Vertex::line(start),
                    Vertex {
                        at: end,
                        through: Some(mid),
                    },
                ],
                width: item.get("width").and_then(|w| w.number(0)).unwrap_or(0.0),
            },
        });
    }
    for item in root.all("via") {
        let Some(at) = point(item.get("at")) else {
            continue;
        };
        let size = item.get("size").and_then(|s| s.number(0)).unwrap_or(0.0);
        let drill = item.get("drill").and_then(|d| d.number(0)).unwrap_or(0.0);
        let layers = item.get("layers").map(Sexpr::texts).unwrap_or_default();
        let span = span(&copper_layers, &expand(&layers));
        let net = net_of(item);
        let Some((from, to)) = span else { continue };
        for layer in &copper_layers[from..=to] {
            board.copper.push(Copper {
                layer: layer.clone(),
                net: net.clone(),
                source: "via".into(),
                shape: Shape::Circle {
                    center: at,
                    radius: size / 2.0,
                },
            });
        }
        board.barrels.push(Barrel {
            at,
            radius: drill / 2.0,
            from: copper_layers[from].clone(),
            to: copper_layers[to].clone(),
            net,
            source: "via".into(),
        });
    }
    for zone in root.all("zone") {
        let net = net_of(zone);
        for fill in zone.all("filled_polygon") {
            let points = vertices(fill.get("pts"));
            if points.len() >= 3 {
                board.copper.push(Copper {
                    layer: layer_of(fill),
                    net: net.clone(),
                    source: "zone".into(),
                    shape: Shape::Polygon { points },
                });
            }
        }
    }

    for footprint in root.all("footprint") {
        read_footprint(
            footprint,
            &mut board,
            &mut edges,
            &net_of,
            &expand,
            &copper_layers,
        );
    }

    board.outline = loops(edges, &mut board.notes);
    if board.outline.is_empty() {
        board
            .notes
            .push("the board has no closed outline on Edge.Cuts".into());
    }
    let unknown = board
        .copper
        .iter()
        .filter(|copper| !copper_layers.contains(&copper.layer))
        .count();
    if unknown > 0 {
        board.notes.push(format!(
            "{unknown} copper items on layers the stackup lacks"
        ));
        board
            .copper
            .retain(|copper| copper_layers.contains(&copper.layer));
    }
    Ok(board)
}

/// The stackup, top first; without one, the board's copper layers with
/// FR4 between them, as thick as the board.
fn stack(root: &Sexpr) -> Vec<Layer> {
    let stackup = root.get("setup").and_then(|setup| setup.get("stackup"));
    let mut stack = Vec::new();
    for layer in stackup.into_iter().flat_map(|s| s.all("layer")) {
        let name = layer.text(0).unwrap_or("").to_owned();
        let kind = layer.get("type").and_then(|t| t.text(0)).unwrap_or("");
        let thickness = layer.get("thickness").and_then(|t| t.number(0));
        match kind {
            "copper" => stack.push(Layer::Copper { name, thickness }),
            "core" | "prepreg" => stack.push(Layer::Dielectric {
                name,
                thickness: thickness.unwrap_or(0.0),
                material: layer
                    .get("material")
                    .and_then(|m| m.text(0))
                    .unwrap_or(FR4.0)
                    .to_owned(),
                epsilon_r: layer
                    .get("epsilon_r")
                    .and_then(|e| e.number(0))
                    .unwrap_or(FR4.1),
                loss_tangent: layer
                    .get("loss_tangent")
                    .and_then(|t| t.number(0))
                    .unwrap_or(FR4.2),
            }),
            _ => {}
        }
    }
    if stack
        .iter()
        .any(|layer| matches!(layer, Layer::Copper { .. }))
    {
        return stack;
    }
    // The copper layers by name, F.Cu, In1.Cu … and B.Cu last.
    let mut copper: Vec<String> = root
        .get("layers")
        .map(|layers| {
            layers
                .args()
                .iter()
                .filter_map(|layer| layer.text(1))
                .filter(|name| name.ends_with(".Cu"))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let rank = |name: &str| match name {
        "F.Cu" => 0,
        "B.Cu" => u32::MAX,
        inner => inner
            .trim_start_matches("In")
            .trim_end_matches(".Cu")
            .parse()
            .unwrap_or(u32::MAX - 1),
    };
    copper.sort_by_key(|name| rank(name));
    if copper.is_empty() {
        copper = vec!["F.Cu".into(), "B.Cu".into()];
    }
    let total = root
        .get("general")
        .and_then(|general| general.get("thickness"))
        .and_then(|t| t.number(0))
        .unwrap_or(DEFAULT_THICKNESS);
    let gaps = (copper.len() - 1).max(1) as f64;
    for (k, name) in copper.iter().enumerate() {
        stack.push(Layer::Copper {
            name: name.clone(),
            thickness: None,
        });
        if k + 1 < copper.len() {
            stack.push(Layer::Dielectric {
                name: format!("dielectric {}", k + 1),
                thickness: total / gaps,
                material: FR4.0.into(),
                epsilon_r: FR4.1,
                loss_tangent: FR4.2,
            });
        }
    }
    stack
}

fn layer_of(item: &Sexpr) -> String {
    item.get("layer")
        .and_then(|l| l.text(0))
        .unwrap_or("")
        .to_owned()
}

fn point(item: Option<&Sexpr>) -> Option<[f64; 2]> {
    let item = item?;
    Some([item.number(0)?, item.number(1)?])
}

/// The points of a `(pts (xy …) (arc (start) (mid) (end)) …)` list.
fn vertices(pts: Option<&Sexpr>) -> Vec<Vertex> {
    let mut points: Vec<Vertex> = Vec::new();
    for item in pts.map(Sexpr::args).unwrap_or_default() {
        match item.head() {
            Some("xy") => {
                if let (Some(x), Some(y)) = (item.number(0), item.number(1)) {
                    points.push(Vertex::line([x, y]));
                }
            }
            Some("arc") => {
                let (Some(start), Some(mid), Some(end)) = (
                    point(item.get("start")),
                    point(item.get("mid")),
                    point(item.get("end")),
                ) else {
                    continue;
                };
                if points
                    .last()
                    .is_none_or(|last| distance(last.at, start) > JOIN)
                {
                    points.push(Vertex::line(start));
                }
                points.push(Vertex {
                    at: end,
                    through: Some(mid),
                });
            }
            _ => {}
        }
    }
    // A loop that ends where it starts.
    if points.len() > 2 && distance(points[0].at, points[points.len() - 1].at) <= JOIN {
        let last = points.pop().expect("long");
        if last.through.is_some() {
            points[0].through = last.through;
        }
    }
    points
}

/// Whether the point lies on the shape, its arcs taken as chords.
fn covers(shape: &Shape, p: [f64; 2]) -> bool {
    match shape {
        Shape::Circle { center, radius } => distance(*center, p) <= *radius,
        Shape::Polygon { points } => {
            let mut inside = false;
            for (k, a) in points.iter().enumerate() {
                let (a, b) = (a.at, points[(k + 1) % points.len()].at);
                if (a[1] > p[1]) != (b[1] > p[1])
                    && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
                {
                    inside = !inside;
                }
            }
            inside
        }
        Shape::Track { points, width } => points.iter().enumerate().any(|(k, a)| {
            let b = points.get(k + 1).map_or(a.at, |b| b.at);
            let (d, e) = (
                [b[0] - a.at[0], b[1] - a.at[1]],
                [p[0] - a.at[0], p[1] - a.at[1]],
            );
            let length = d[0] * d[0] + d[1] * d[1];
            let t = if length > 0.0 {
                ((e[0] * d[0] + e[1] * d[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            distance([a.at[0] + t * d[0], a.at[1] + t * d[1]], p) <= width / 2.0
        }),
    }
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Turns `p` by `degrees` counterclockwise as KiCad shows it, y down.
fn turn(p: [f64; 2], degrees: f64) -> [f64; 2] {
    let (s, c) = degrees.to_radians().sin_cos();
    [p[0] * c + p[1] * s, -p[0] * s + p[1] * c]
}

/// A drawing: its kind's points, filled or a line of `width`.
enum Drawing {
    /// Open, a line of `width` along it; closed (`filled`), a region.
    Points {
        points: Vec<Vertex>,
        closed: bool,
        width: f64,
        filled: bool,
    },
    Circle {
        center: [f64; 2],
        radius: f64,
        width: f64,
        filled: bool,
    },
}

impl Drawing {
    /// Its edge, as a piece of the outline, and whether it is a loop.
    fn outline(&self) -> (Vec<Vertex>, bool) {
        match self {
            Drawing::Points { points, closed, .. } => (points.clone(), *closed),
            Drawing::Circle { center, radius, .. } => (circle_loop(*center, *radius), true),
        }
    }

    /// Its copper.
    fn copper(&self) -> Shape {
        match self {
            Drawing::Points {
                points,
                filled: true,
                ..
            } if points.len() >= 3 => Shape::Polygon {
                points: points.clone(),
            },
            Drawing::Points {
                points,
                closed,
                width,
                ..
            } => {
                let mut points = points.clone();
                if *closed && let Some(&first) = points.first() {
                    points.push(Vertex {
                        at: first.at,
                        through: first.through,
                    });
                    points[0].through = None;
                }
                Shape::Track {
                    points,
                    width: *width,
                }
            }
            Drawing::Circle {
                center,
                radius,
                filled: true,
                width,
            } => Shape::Circle {
                center: *center,
                radius: radius + width / 2.0,
            },
            Drawing::Circle {
                center,
                radius,
                width,
                ..
            } => {
                let mut points = circle_loop(*center, *radius);
                points.push(points[0]);
                points[0].through = None;
                Shape::Track {
                    points,
                    width: *width,
                }
            }
        }
    }
}

/// A circle as a loop of two arcs.
pub(crate) fn circle_loop(center: [f64; 2], radius: f64) -> Vec<Vertex> {
    let at = |angle: f64| {
        let (s, c) = angle.sin_cos();
        [center[0] + radius * c, center[1] + radius * s]
    };
    use std::f64::consts::FRAC_PI_2 as QUARTER;
    vec![
        Vertex {
            at: at(0.0),
            through: Some(at(3.0 * QUARTER)),
        },
        Vertex {
            at: at(2.0 * QUARTER),
            through: Some(at(QUARTER)),
        },
    ]
}

/// A `gr_…` or `fp_…` drawing of `kind` (`line`, `arc`, `rect`, `circle`,
/// `poly`), its points through `place`.
fn drawing(kind: &str, item: &Sexpr, place: &dyn Fn([f64; 2]) -> [f64; 2]) -> Option<Drawing> {
    let width = item
        .get("stroke")
        .and_then(|stroke| stroke.get("width"))
        .or_else(|| item.get("width"))
        .and_then(|w| w.number(0))
        .unwrap_or(0.0);
    let filled = item
        .get("fill")
        .and_then(|f| f.text(0))
        .is_some_and(|fill| matches!(fill, "yes" | "solid"));
    let at = |name: &str| point(item.get(name)).map(place);
    Some(match kind {
        "line" => Drawing::Points {
            points: vec![Vertex::line(at("start")?), Vertex::line(at("end")?)],
            closed: false,
            width,
            filled: false,
        },
        "arc" => Drawing::Points {
            points: vec![
                Vertex::line(at("start")?),
                Vertex {
                    at: at("end")?,
                    through: Some(at("mid")?),
                },
            ],
            closed: false,
            width,
            filled: false,
        },
        "rect" => {
            let (a, b) = (point(item.get("start"))?, point(item.get("end"))?);
            Drawing::Points {
                points: [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]]
                    .into_iter()
                    .map(|p| Vertex::line(place(p)))
                    .collect(),
                closed: true,
                width,
                filled,
            }
        }
        "circle" => {
            let center = at("center")?;
            let end = at("end")?;
            Drawing::Circle {
                center,
                radius: distance(center, end),
                width,
                filled,
            }
        }
        "poly" => {
            let points: Vec<Vertex> = vertices(item.get("pts"))
                .into_iter()
                .map(|v| Vertex {
                    at: place(v.at),
                    through: v.through.map(place),
                })
                .collect();
            Drawing::Points {
                points,
                closed: true,
                width,
                filled,
            }
        }
        _ => return None,
    })
}

/// The copper layers from the first to the last of `layers`, in the
/// stack's order.
fn span(order: &[String], layers: &[String]) -> Option<(usize, usize)> {
    let found: Vec<usize> = layers
        .iter()
        .filter_map(|layer| order.iter().position(|name| name == layer))
        .collect();
    Some((*found.iter().min()?, *found.iter().max()?))
}

fn read_footprint(
    footprint: &Sexpr,
    board: &mut Board,
    edges: &mut Vec<(Vec<Vertex>, bool)>,
    net_of: &dyn Fn(&Sexpr) -> String,
    expand: &dyn Fn(&[&str]) -> Vec<String>,
    copper_layers: &[String],
) {
    let at = footprint.get("at");
    let origin = [
        at.and_then(|a| a.number(0)).unwrap_or(0.0),
        at.and_then(|a| a.number(1)).unwrap_or(0.0),
    ];
    let angle = at.and_then(|a| a.number(2)).unwrap_or(0.0);
    let place = |p: [f64; 2]| {
        let turned = turn(p, angle);
        [origin[0] + turned[0], origin[1] + turned[1]]
    };
    let property = |name: &str| -> Option<String> {
        footprint
            .all("property")
            .find(|p| p.text(0) == Some(name))
            .and_then(|p| p.text(1))
            .or_else(|| {
                // KiCad 6 keeps reference and value as texts.
                footprint
                    .all("fp_text")
                    .find(|t| t.text(0) == Some(&name.to_lowercase()))
                    .and_then(|t| t.text(1))
            })
            .map(str::to_owned)
    };
    let reference = property("Reference").unwrap_or_else(|| "?".into());
    let dnp = footprint.get("attr").is_some_and(|attr| attr.has("dnp"));

    for item in footprint.args() {
        let Some(kind) = item.head().and_then(|head| head.strip_prefix("fp_")) else {
            continue;
        };
        let layer = layer_of(item);
        if layer != "Edge.Cuts" && !copper_layers.contains(&layer) {
            continue;
        }
        let Some(piece) = drawing(kind, item, &place) else {
            continue;
        };
        if layer == "Edge.Cuts" {
            edges.push(piece.outline());
        } else {
            board.copper.push(Copper {
                layer,
                net: net_of(item),
                source: format!("copper {reference}"),
                shape: piece.copper(),
            });
        }
    }

    let mut pads = Vec::new();
    for pad in footprint.all("pad") {
        let number = pad.text(0).unwrap_or("").to_owned();
        let kind = pad.text(1).unwrap_or("");
        let form = pad.text(2).unwrap_or("rect");
        let at = pad.get("at");
        let offset = [
            at.and_then(|a| a.number(0)).unwrap_or(0.0),
            at.and_then(|a| a.number(1)).unwrap_or(0.0),
        ];
        // The pad's angle in the file is its own on the board, the
        // footprint's included.
        let pad_angle = at.and_then(|a| a.number(2)).unwrap_or(0.0);
        let center = place(offset);
        let size = pad.get("size");
        let (w, h) = (
            size.and_then(|s| s.number(0)).unwrap_or(0.0),
            size.and_then(|s| s.number(1)).unwrap_or(0.0),
        );
        let layers = expand(&pad.get("layers").map(Sexpr::texts).unwrap_or_default());
        let net = net_of(pad);
        let name = format!("pad {reference}.{number}");
        let drill = pad.get("drill");
        let drill_radius = drill
            .and_then(|d| {
                d.args()
                    .iter()
                    .filter_map(|a| a.atom()?.parse::<f64>().ok())
                    .next()
            })
            .map(|d| d / 2.0);
        if kind == "np_thru_hole" {
            if let Some(radius) = drill_radius {
                board.holes.push((center, radius));
            }
            continue;
        }
        let local = |p: [f64; 2]| {
            let turned = turn(p, pad_angle);
            [center[0] + turned[0], center[1] + turned[1]]
        };
        let shapes = pad_shapes(form, pad, (w, h), center, &local);
        for layer in &layers {
            for shape in &shapes {
                board.copper.push(Copper {
                    layer: layer.clone(),
                    net: net.clone(),
                    source: name.clone(),
                    shape: shape.clone(),
                });
            }
        }
        if kind == "thru_hole"
            && let (Some(radius), Some((from, to))) = (drill_radius, span(copper_layers, &layers))
        {
            board.barrels.push(Barrel {
                at: center,
                radius,
                from: copper_layers[from].clone(),
                to: copper_layers[to].clone(),
                net: net.clone(),
                source: name.clone(),
            });
        }
        if !layers.is_empty() {
            pads.push(Pad {
                number,
                center,
                size: [w, h],
                layers,
                net,
            });
        }
    }
    board.footprints.push(Footprint {
        reference,
        value: property("Value").unwrap_or_default(),
        sim_device: property("Sim.Device"),
        sim_params: property("Sim.Params"),
        sim_pins: property("Sim.Pins"),
        part_number: PART_NUMBER_FIELDS
            .iter()
            .chain(&["Sim.Name"])
            .find_map(|name| {
                property(name)
                    .map(|number| number.trim().to_owned())
                    .filter(|number| !number.is_empty() && number != "~")
            }),
        dnp,
        pads,
    });
}

/// A pad of a footprint file, in the footprint's frame: mm, y down.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePad {
    /// Empty for a pad without a number.
    pub number: String,
    pub center: [f64; 2],
    pub size: [f64; 2],
    /// Its own turn, degrees.
    pub angle: f64,
    /// Its copper layers: `F.Cu`, `B.Cu` or both.
    pub layers: Vec<String>,
    /// A plated hole's drill, for a `thru_hole` pad.
    pub drill: Option<f64>,
    /// Its copper, on each of its layers.
    pub shapes: Vec<Shape>,
}

/// A footprint file (`.kicad_mod`): its footprint's name, its pads with
/// copper, and what it has that is left out.
pub fn read_footprint_file(text: &str) -> Result<(String, Vec<FilePad>, Vec<String>), String> {
    let root = sexpr::parse(text)?;
    if !matches!(root.head(), Some("footprint" | "module")) {
        return Err("this is no KiCad footprint file: it does not start with (footprint …)".into());
    }
    let name = root
        .text(0)
        .filter(|name| !name.is_empty())
        .ok_or("the footprint has no name")?;
    // A library's name before the colon is no part of the footprint's.
    let name = name.rsplit(':').next().unwrap_or(name).to_owned();
    let mut pads = Vec::new();
    let mut left: BTreeMap<&str, usize> = BTreeMap::new();
    for pad in root.all("pad") {
        let number = pad.text(0).unwrap_or("").to_owned();
        let kind = pad.text(1).unwrap_or("");
        let form = pad.text(2).unwrap_or("rect");
        if kind == "np_thru_hole" {
            *left.entry("unplated holes").or_default() += 1;
            continue;
        }
        let mut layers = Vec::new();
        for layer in pad.get("layers").map(Sexpr::texts).unwrap_or_default() {
            match layer {
                "*.Cu" | "F&B.Cu" => layers.extend(["F.Cu".to_owned(), "B.Cu".to_owned()]),
                "F.Cu" | "B.Cu" => layers.push(layer.to_owned()),
                _ => {}
            }
        }
        layers.dedup();
        if layers.is_empty() {
            *left.entry("pads without copper").or_default() += 1;
            continue;
        }
        if number.is_empty() {
            *left.entry("pads without a number").or_default() += 1;
            continue;
        }
        let at = pad.get("at");
        let center = [
            at.and_then(|a| a.number(0)).unwrap_or(0.0),
            at.and_then(|a| a.number(1)).unwrap_or(0.0),
        ];
        let angle = at.and_then(|a| a.number(2)).unwrap_or(0.0);
        let size = pad.get("size");
        let (w, h) = (
            size.and_then(|s| s.number(0)).unwrap_or(0.0),
            size.and_then(|s| s.number(1)).unwrap_or(0.0),
        );
        let local = |p: [f64; 2]| {
            let turned = turn(p, angle);
            [center[0] + turned[0], center[1] + turned[1]]
        };
        let drill = pad.get("drill").and_then(|d| {
            d.args()
                .iter()
                .filter_map(|a| a.atom()?.parse::<f64>().ok())
                .next()
        });
        pads.push(FilePad {
            number,
            center,
            size: [w, h],
            angle,
            layers,
            drill: (kind == "thru_hole").then_some(drill).flatten(),
            shapes: pad_shapes(form, pad, (w, h), center, &local),
        });
    }
    for item in root.args() {
        let Some(head) = item.head() else { continue };
        let kind = match head {
            "fp_text" | "property" => continue,
            "model" => "3D models",
            _ if head.starts_with("fp_") => "drawings (silkscreen, courtyard, fabrication)",
            "zone" => "zones",
            _ => continue,
        };
        *left.entry(kind).or_default() += 1;
    }
    if pads.is_empty() {
        return Err(format!(
            "footprint '{name}' has no numbered pad with copper"
        ));
    }
    let notes = left
        .into_iter()
        .map(|(what, count)| format!("{count} {what} left out"))
        .collect();
    Ok((name, pads, notes))
}

/// A pad's copper, its corners through `local` (its frame on the board).
fn pad_shapes(
    form: &str,
    pad: &Sexpr,
    (w, h): (f64, f64),
    center: [f64; 2],
    local: &dyn Fn([f64; 2]) -> [f64; 2],
) -> Vec<Shape> {
    let (a, b) = (w / 2.0, h / 2.0);
    let rectangle = || Shape::Polygon {
        points: [[-a, -b], [a, -b], [a, b], [-a, b]]
            .into_iter()
            .map(|p| Vertex::line(local(p)))
            .collect(),
    };
    let stadium = || {
        if (w - h).abs() < 1e-9 {
            return Shape::Circle {
                center,
                radius: w / 2.0,
            };
        }
        let half = (w - h).abs() / 2.0;
        let ends = if w > h {
            [[-half, 0.0], [half, 0.0]]
        } else {
            [[0.0, -half], [0.0, half]]
        };
        Shape::Track {
            points: ends.into_iter().map(|p| Vertex::line(local(p))).collect(),
            width: w.min(h),
        }
    };
    match form {
        "circle" => vec![Shape::Circle {
            center,
            radius: w / 2.0,
        }],
        "oval" => vec![stadium()],
        "roundrect" => {
            let ratio = pad
                .get("roundrect_rratio")
                .and_then(|r| r.number(0))
                .unwrap_or(0.25);
            let r = ratio * w.min(h);
            if r <= 1e-9 {
                return vec![rectangle()];
            }
            if r >= w.min(h) / 2.0 - 1e-9 {
                return vec![stadium()];
            }
            // Each corner an arc from one side to the next, through its
            // middle at 45°.
            let k = r * (1.0 - std::f64::consts::FRAC_1_SQRT_2);
            let v = |p: [f64; 2], through: Option<[f64; 2]>| Vertex {
                at: local(p),
                through: through.map(local),
            };
            vec![Shape::Polygon {
                points: vec![
                    v([-a + r, -b], Some([-a + k, -b + k])),
                    v([a - r, -b], None),
                    v([a, -b + r], Some([a - k, -b + k])),
                    v([a, b - r], None),
                    v([a - r, b], Some([a - k, b - k])),
                    v([-a + r, b], None),
                    v([-a, b - r], Some([-a + k, b - k])),
                    v([-a, -b + r], None),
                ],
            }]
        }
        "custom" => {
            let mut shapes = Vec::new();
            for primitive in pad.get("primitives").map(Sexpr::args).unwrap_or_default() {
                let Some(kind) = primitive.head().and_then(|h| h.strip_prefix("gr_")) else {
                    continue;
                };
                if let Some(piece) = drawing(kind, primitive, local) {
                    shapes.push(piece.copper());
                }
            }
            // The pad is its anchor joined with its primitives: an anchor
            // inside one of them adds nothing, and as a piece of its own
            // (ours are 0.01 mm) it would only ask the mesh for cells that
            // small.
            let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
                .map(|[sx, sy]| local([sx * w / 2.0, sy * h / 2.0]));
            let covered = shapes
                .iter()
                .any(|shape| corners.iter().all(|&corner| covers(shape, corner)));
            if !covered {
                let anchor = pad
                    .get("options")
                    .and_then(|o| o.get("anchor"))
                    .and_then(|a| a.text(0))
                    .unwrap_or("rect");
                shapes.insert(
                    0,
                    if anchor == "circle" {
                        Shape::Circle {
                            center,
                            radius: w / 2.0,
                        }
                    } else {
                        rectangle()
                    },
                );
            }
            shapes
        }
        // Rectangles, and trapezoids and chamfered pads near enough.
        _ => vec![rectangle()],
    }
}

/// Joins the outline's pieces into loops, the largest first.
fn loops(pieces: Vec<(Vec<Vertex>, bool)>, notes: &mut Vec<String>) -> Vec<Vec<Vertex>> {
    // Pieces already closed: rectangles, circles, polygons.
    let (closed, open): (Vec<_>, Vec<_>) = pieces.into_iter().partition(|(_, closed)| *closed);
    let mut done: Vec<Vec<Vertex>> = closed.into_iter().map(|(piece, _)| piece).collect();
    let mut pieces: Vec<Vec<Vertex>> = open
        .into_iter()
        .map(|(piece, _)| piece)
        .filter(|piece| piece.len() >= 2)
        .collect();
    while let Some(mut chain) = pieces.pop() {
        loop {
            let end = chain.last().expect("piece").at;
            if distance(end, chain[0].at) <= JOIN && chain.len() > 2 {
                let last = chain.pop().expect("long");
                chain[0].through = last.through;
                done.push(chain);
                break;
            }
            let next = pieces.iter().position(|piece| {
                distance(piece[0].at, end) <= JOIN
                    || distance(piece[piece.len() - 1].at, end) <= JOIN
            });
            let Some(k) = next else {
                notes.push(format!(
                    "an outline piece ending at ({:.3}, {:.3}) mm joins nothing; it was left out",
                    end[0], end[1]
                ));
                break;
            };
            let piece = pieces.swap_remove(k);
            let piece = if distance(piece[0].at, end) <= JOIN {
                piece
            } else {
                reversed(&piece)
            };
            chain.extend(piece.into_iter().skip(1));
        }
    }
    done.sort_by(|a, b| area(b).abs().total_cmp(&area(a).abs()));
    done
}

/// The same edges the other way: each arc's point moves to the edge's
/// other end.
fn reversed(piece: &[Vertex]) -> Vec<Vertex> {
    let n = piece.len();
    (0..n)
        .map(|k| Vertex {
            at: piece[n - 1 - k].at,
            through: if k == 0 { None } else { piece[n - k].through },
        })
        .collect()
}

/// The area a loop's points enclose, arcs taken by their middle points.
fn area(points: &[Vertex]) -> f64 {
    let mut corners = Vec::new();
    for v in points {
        if let Some(through) = v.through {
            corners.push(through);
        }
        corners.push(v.at);
    }
    let n = corners.len();
    (0..n)
        .map(|k| {
            let (a, b) = (corners[k], corners[(k + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        / 2.0
}

/// A component's kind and value from its value text: `10k`, `4k7`,
/// `2.2nH`, `100nF`, `0R`.
pub fn component(footprint: &Footprint) -> Option<(char, f64)> {
    let (number, unit) = si_value(&value_text(footprint))?;
    let by_unit = match unit {
        Some('F') => Some('C'),
        Some('H') => Some('L'),
        Some('R') | Some('Ω') => Some('R'),
        _ => None,
    };
    let (by_device, by_reference) = kinds(footprint);
    let kind = by_device.or(by_unit).or(by_reference)?;
    Some((kind, number))
}

/// Whether a part is a diode: by its `Sim.Device` `D`, or without one, by
/// a reference starting with `D` alone (`D1`, not `DS1`).
pub fn is_diode(footprint: &Footprint) -> bool {
    match footprint.sim_device.as_deref().map(str::trim) {
        Some(device) => device.eq_ignore_ascii_case("d"),
        None => {
            let letters: String = footprint
                .reference
                .chars()
                .take_while(char::is_ascii_alphabetic)
                .collect();
            letters == "D"
        }
    }
}

/// A diode part's anode and cathode pad numbers: by `Sim.Pins` (`1=K
/// 2=A`), else pads named `A` and `K`, else pads 1 (cathode) and 2
/// (anode) of a two-pad part; why not, when none of these finds them.
pub fn diode_pads(footprint: &Footprint) -> Result<[String; 2], String> {
    let mut numbers: Vec<&str> = footprint
        .pads
        .iter()
        .map(|pad| pad.number.as_str())
        .filter(|number| !number.is_empty())
        .collect();
    numbers.sort_unstable();
    numbers.dedup();
    let find = |name: &str| {
        numbers
            .iter()
            .find(|number| number.eq_ignore_ascii_case(name))
            .map(|number| (*number).to_owned())
    };
    if let Some(pins) = &footprint.sim_pins {
        let mut anode = None;
        let mut cathode = None;
        for pair in pins.split_whitespace() {
            let Some((pad, pin)) = pair.split_once('=') else {
                continue;
            };
            if !numbers.contains(&pad) {
                return Err(format!(
                    "its Sim.Pins name pad {pad}, which it doesn't have"
                ));
            }
            match pin.to_ascii_uppercase().as_str() {
                "A" | "+" => anode = Some(pad.to_owned()),
                "K" | "C" | "-" => cathode = Some(pad.to_owned()),
                _ => {}
            }
        }
        return match (anode, cathode) {
            (Some(anode), Some(cathode)) => Ok([anode, cathode]),
            _ => Err(format!(
                "its Sim.Pins '{pins}' don't name an anode (A) and a cathode (K)"
            )),
        };
    }
    if let (Some(anode), Some(cathode)) = (find("A"), find("K")) {
        return Ok([anode, cathode]);
    }
    if numbers == ["1", "2"] {
        return Ok(["2".into(), "1".into()]);
    }
    Err(format!(
        "it has {} pads, and no Sim.Pins say which are its anode and cathode",
        numbers.len()
    ))
}

/// A part that is a resistor, inductor or capacitor by its `Sim.Device`
/// or reference but whose value doesn't read: its kind and that value.
pub fn unread_component(footprint: &Footprint) -> Option<(char, String)> {
    if component(footprint).is_some() {
        return None;
    }
    let (by_device, by_reference) = kinds(footprint);
    Some((by_device.or(by_reference)?, value_text(footprint)))
}

/// A part's value as written: from Sim.Params (`r=10k`, `c=1p`), else
/// its value field.
fn value_text(footprint: &Footprint) -> String {
    let params = footprint.sim_params.as_deref().and_then(|params| {
        params.split_whitespace().find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            matches!(key.to_ascii_lowercase().as_str(), "r" | "c" | "l").then(|| value.to_owned())
        })
    });
    params.unwrap_or_else(|| footprint.value.clone())
}

/// A part's kind by its `Sim.Device`, and by its reference.
fn kinds(footprint: &Footprint) -> (Option<char>, Option<char>) {
    let kind_of = |text: &str| -> Option<char> {
        match text.trim().to_ascii_uppercase().as_str() {
            "R" | "RES" | "RESISTOR" => Some('R'),
            "C" | "CAP" | "CAPACITOR" => Some('C'),
            "L" | "IND" | "INDUCTOR" => Some('L'),
            _ => None,
        }
    };
    let by_device = footprint.sim_device.as_deref().and_then(kind_of);
    let by_reference = footprint
        .reference
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>();
    let by_reference = match by_reference.as_str() {
        "R" => Some('R'),
        "C" => Some('C'),
        "L" | "FB" => Some('L'),
        _ => None,
    };
    (by_device, by_reference)
}

/// A value with an SI prefix, the prefix standing for the decimal point
/// as in `4k7`, and its unit letter: `2.2nH` is (2.2e-9, H).
fn si_value(text: &str) -> Option<(f64, Option<char>)> {
    let text = text.split_whitespace().next()?;
    let prefix = |c: char| -> Option<i32> {
        Some(match c {
            'f' => -15,
            'p' => -12,
            'n' => -9,
            'u' | 'µ' | 'μ' => -6,
            'm' => -3,
            'k' | 'K' => 3,
            'M' => 6,
            'G' => 9,
            _ => return None,
        })
    };
    let chars: Vec<char> = text.chars().collect();
    let digits_end = chars
        .iter()
        .position(|c| !(c.is_ascii_digit() || *c == '.'))
        .unwrap_or(chars.len());
    if digits_end == 0 {
        return None;
    }
    let whole: String = chars[..digits_end].iter().collect();
    let mut scale = 0;
    let mut rest = &chars[digits_end..];
    let mut fraction = String::new();
    // A prefix, or R/F/H standing for the point (`4R7`), then more digits.
    if let Some(&c) = rest.first()
        && (prefix(c).is_some() || matches!(c, 'R' | 'r'))
    {
        if c == 'm' && rest.get(1) == Some(&'e') {
            // "meg" is SPICE's mega.
            scale = 6;
            rest = &rest[rest.len().min(3)..];
        } else {
            scale = prefix(c).unwrap_or(0);
            rest = &rest[1..];
        }
        let more = rest
            .iter()
            .position(|c| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        fraction = rest[..more].iter().collect();
        rest = &rest[more..];
        if c == 'R' || c == 'r' {
            return Some((
                format!("{whole}.{fraction}")
                    .trim_end_matches('.')
                    .parse::<f64>()
                    .ok()?,
                Some('R'),
            ));
        }
    }
    let digits = if fraction.is_empty() {
        whole
    } else {
        format!("{whole}.{fraction}")
    };
    let unit = rest
        .iter()
        .find(|c| c.is_alphabetic() || **c == 'Ω')
        .copied();
    let unit = match unit {
        Some('F' | 'f') => Some('F'),
        Some('H' | 'h') => Some('H'),
        Some('R' | 'Ω' | 'O' | 'o') => Some('R'),
        other => other,
    };
    // Parsed with its exponent, so 2.2n is 2.2e-9 to the last bit.
    let value: f64 = format!("{digits}e{scale}").parse().ok()?;
    Some((value, unit))
}

#[cfg(test)]
mod tests;
