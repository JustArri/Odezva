//! Footprint files (`.kicad_mod`) a project keeps by their footprint's
//! name, and the pads a drawn board's part takes from them or from a
//! built-in chip size ([design](../../../book/src/design/hf-pcb-editor.md)).

use crate::{
    Real,
    data::{
        board::{BoardText, MM, hash, place},
        geometry::Point,
        kicad::{self, FilePad},
        node::NodeId,
        object::{Shape, Vertex},
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex, OnceLock},
};

/// A footprint file the project keeps: its name, for people, and its text.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FootprintFile {
    pub file_name: String,
    pub content: BoardText,
}

/// The project's footprint files, by the name their footprint gives.
pub type FootprintFiles = BTreeMap<String, FootprintFile>;

/// A footprint file to keep.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FootprintInput {
    pub file_name: String,
    /// The file's text.
    pub content: String,
}

/// A kept footprint: its name, file, pad numbers and the parts using it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FootprintInfo {
    /// What a part's `package` names it by.
    pub name: String,
    pub file_name: String,
    /// Its text's hash: changes with the file.
    pub source: String,
    /// Its pads' numbers, each once, in the file's order.
    pub pads: Vec<String>,
    /// What the file has that is left out.
    pub notes: Vec<String>,
    /// The parts whose package it is.
    pub parts: Vec<NodeId>,
}

/// A footprint file as read: its name, pads and notes.
pub type Read = (String, Vec<FilePad>, Vec<String>);

/// The footprint in `text`, read once per text.
pub fn read(text: &str) -> Result<Arc<Read>, String> {
    type Cache = Mutex<HashMap<String, Arc<Read>>>;
    static CACHE: OnceLock<Cache> = OnceLock::new();
    let key = hash(text);
    let cache = CACHE.get_or_init(Default::default);
    if let Some(read) = cache.lock().expect("cache").get(&key) {
        return Ok(read.clone());
    }
    let read = Arc::new(kicad::read_footprint_file(text)?);
    let mut cache = cache.lock().expect("cache");
    if cache.len() >= 64 {
        cache.clear();
    }
    cache.insert(key, read.clone());
    Ok(read)
}

/// Its pads' numbers, each once, in order.
pub fn pad_numbers(pads: &[FilePad]) -> Vec<String> {
    let mut numbers: Vec<String> = Vec::new();
    for pad in pads {
        if !numbers.contains(&pad.number) {
            numbers.push(pad.number.clone());
        }
    }
    numbers
}

/// Which copper a pad is on, from the side its part is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sides {
    /// Its part's layer.
    Own,
    /// The outer copper layer across the board from it.
    Other,
    /// Every copper layer, through a plated hole.
    All,
}

/// A part's pad before it is placed, in the footprint's frame: m, y up.
#[derive(Debug, Clone, PartialEq)]
pub struct LocalPad {
    pub number: String,
    pub center: [Real; 2],
    /// Half its size along its axes.
    pub half: [Real; 2],
    /// Its own turn, radians.
    pub angle: Real,
    pub sides: Sides,
    pub shapes: Vec<Shape<Real>>,
    /// A plated hole's drill.
    pub drill: Option<Real>,
}

impl LocalPad {
    /// A rectangle of `size`, m, at `center`: a built-in chip's pad.
    pub fn rectangle(number: &str, center: [Real; 2], size: [Real; 2]) -> LocalPad {
        let [w, h] = size.map(|v| v / 2.0);
        LocalPad {
            number: number.to_owned(),
            center,
            half: [w, h],
            angle: 0.0,
            sides: Sides::Own,
            shapes: vec![Shape::Polygon {
                points: [[-w, -h], [w, -h], [w, h], [-w, h]]
                    .iter()
                    .map(|c| vertex([center[0] + c[0], center[1] + c[1]]))
                    .collect(),
                holes: Vec::new(),
            }],
            drill: None,
        }
    }

    /// A footprint file's pad.
    pub fn of(pad: &FilePad) -> LocalPad {
        let front = pad.layers.iter().any(|l| l == "F.Cu");
        let back = pad.layers.iter().any(|l| l == "B.Cu");
        LocalPad {
            number: pad.number.clone(),
            center: place(pad.center),
            half: pad.size.map(|v| v * MM / 2.0),
            angle: pad.angle.to_radians(),
            sides: match (front, back) {
                (true, true) => Sides::All,
                (false, true) => Sides::Other,
                _ => Sides::Own,
            },
            shapes: pad
                .shapes
                .iter()
                .filter_map(crate::data::board::copper_profile)
                .collect(),
            drill: pad.drill.map(|d| d * MM),
        }
    }

    /// The pad placed: mirrored in x first when its part is on the bottom,
    /// then turned by `angle` about the part's origin and moved to `at`.
    pub fn placed(&self, mirrored: bool, angle: Real, at: [Real; 2]) -> LocalPad {
        let (sin, cos) = angle.sin_cos();
        let map = |p: [Real; 2]| {
            let p = if mirrored { [-p[0], p[1]] } else { p };
            [
                at[0] + cos * p[0] - sin * p[1],
                at[1] + sin * p[0] + cos * p[1],
            ]
        };
        LocalPad {
            number: self.number.clone(),
            center: map(self.center),
            half: self.half,
            angle: angle + if mirrored { -self.angle } else { self.angle },
            sides: self.sides,
            shapes: self.shapes.iter().map(|s| mapped(s, &map)).collect(),
            drill: self.drill,
        }
    }
}

fn vertex(p: [Real; 2]) -> Vertex<Real> {
    Vertex::from(Point {
        anchor: None,
        x: Some(p[0]),
        y: Some(p[1]),
        z: None,
    })
}

/// A plane shape of numbers with every point moved by `map`.
fn mapped(shape: &Shape<Real>, map: &dyn Fn([Real; 2]) -> [Real; 2]) -> Shape<Real> {
    let point = |p: &Point<Real>| {
        let [x, y] = map([p.x.unwrap_or(0.0), p.y.unwrap_or(0.0)]);
        Point {
            anchor: None,
            x: Some(x),
            y: Some(y),
            z: None,
        }
    };
    let vertices = |points: &[Vertex<Real>]| {
        points
            .iter()
            .map(|v| {
                let [x, y] = map([v.x.unwrap_or(0.0), v.y.unwrap_or(0.0)]);
                Vertex {
                    x: Some(x),
                    y: Some(y),
                    through: v.through.as_ref().map(point),
                    ..v.clone()
                }
            })
            .collect::<Vec<_>>()
    };
    match shape {
        Shape::Polygon { points, holes } => Shape::Polygon {
            points: vertices(points),
            holes: holes.iter().map(|hole| vertices(hole)).collect(),
        },
        Shape::Circle { center, radius } => Shape::Circle {
            center: point(center),
            radius: *radius,
        },
        Shape::Path {
            points,
            width,
            ends,
        } => Shape::Path {
            points: vertices(points),
            width: *width,
            ends: *ends,
        },
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOT23: &str = r#"(footprint "Test:SOT-23-test"
        (layer "F.Cu")
        (descr "a test footprint of our own")
        (property "Reference" "REF**" (at 0 -2.5 0) (layer "F.SilkS"))
        (fp_line (start -0.7 -1.5) (end 0.7 -1.5) (layer "F.SilkS") (width 0.12))
        (pad "1" smd roundrect (at -0.95 1.1) (size 0.6 1.0) (layers "F.Cu" "F.Paste" "F.Mask")
            (roundrect_rratio 0.25))
        (pad "2" smd rect (at 0.95 1.1) (size 0.6 1.0) (layers "F.Cu" "F.Paste" "F.Mask"))
        (pad "3" smd rect (at 0 -1.1 90) (size 0.6 1.0) (layers "F.Cu" "F.Paste" "F.Mask"))
        (pad "" np_thru_hole circle (at 0 0) (size 0.5 0.5) (drill 0.5) (layers "*.Cu" "*.Mask"))
        (model "${KICAD8_3DMODEL_DIR}/x.wrl"))"#;

    #[test]
    fn a_footprint_file_gives_its_pads_in_our_frame() {
        let (name, pads, notes) = kicad::read_footprint_file(SOT23).unwrap();
        assert_eq!(name, "SOT-23-test");
        assert_eq!(pad_numbers(&pads), ["1", "2", "3"]);
        assert!(notes.iter().any(|n| n.contains("unplated")));
        assert!(notes.iter().any(|n| n.contains("3D models")));
        let three = LocalPad::of(&pads[2]);
        // y turns over: KiCad's runs down.
        assert!((three.center[1] - 1.1e-3).abs() < 1e-12);
        assert!((three.angle - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert_eq!(three.sides, Sides::Own);
        // On the bottom, mirrored in x; turned a quarter, x goes to y.
        let one = LocalPad::of(&pads[0]);
        let bottom = one.placed(true, 0.0, [0.0, 0.0]);
        assert!((bottom.center[0] - 0.95e-3).abs() < 1e-12);
        let turned = one.placed(false, std::f64::consts::FRAC_PI_2, [1e-3, 0.0]);
        assert!((turned.center[0] - (1e-3 + 1.1e-3)).abs() < 1e-12);
        assert!((turned.center[1] + 0.95e-3).abs() < 1e-12);
    }

    #[test]
    fn a_through_hole_pad_is_on_every_layer_with_its_drill() {
        let text = r#"(footprint "Conn"
            (pad "1" thru_hole circle (at 0 0) (size 1.7 1.7) (drill 1.0) (layers "*.Cu" "*.Mask"))
            (pad "2" thru_hole oval (at 2.54 0) (size 1.7 1.7) (drill 1.0) (layers "*.Cu" "*.Mask")))"#;
        let (_, pads, _) = kicad::read_footprint_file(text).unwrap();
        let pad = LocalPad::of(&pads[0]);
        assert_eq!(pad.sides, Sides::All);
        assert_eq!(pad.drill, Some(1e-3));
        assert!(kicad::read_footprint_file("(kicad_pcb)").is_err());
    }

    #[test]
    fn a_custom_pads_anchor_inside_its_primitives_is_no_piece_of_its_own() {
        let text = r#"(footprint "Block"
            (pad "1" smd custom (at 0 0) (size 0.01 0.01) (layers "F.Cu")
              (options (clearance outline) (anchor circle))
              (primitives (gr_poly (pts (xy -1 -1) (xy 1 -1) (xy 1 1) (xy -1 1)) (width 0) (fill yes))))
            (pad "2" smd custom (at 5 0) (size 3 3) (layers "F.Cu")
              (options (clearance outline) (anchor rect))
              (primitives (gr_poly (pts (xy -1 -1) (xy 1 -1) (xy 1 1) (xy -1 1)) (width 0) (fill yes)))))"#;
        let (_, pads, _) = kicad::read_footprint_file(text).unwrap();
        assert_eq!(pads[0].shapes.len(), 1, "{:?}", pads[0].shapes);
        assert_eq!(pads[1].shapes.len(), 2, "a larger anchor adds copper");
    }
}
