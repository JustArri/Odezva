//! A drawn board out to KiCad: one footprint whose pads are its nets'
//! copper, and a symbol with a pin per net
//! ([design](../../../book/src/design/hf-pcb-editor.md)).

use crate::{
    Real,
    data::{
        drawn_board::{Drawn, loops},
        drawn_fill::areas_of,
        node::NodeId,
        project::ProjectDefinition,
        regions::{self, Area, Set},
    },
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt::Write};

/// A drawn board as KiCad files: a footprint, a symbol, the parts to place
/// beside it, and what was left out.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KicadExport {
    /// The footprint's file name, `<board>.kicad_mod`.
    pub file_name: String,
    /// The footprint, in KiCad 8's format.
    pub footprint: String,
    /// The symbol's file name, `<board>.kicad_sym`.
    pub symbol_file_name: String,
    /// A symbol library holding the board's symbol, a pin per net.
    pub symbol: String,
    /// The parts, each a footprint of its own to place on the board.
    pub parts: Vec<ExportPart>,
    pub notes: Vec<String>,
}

/// A part to place beside the exported footprint, in its frame: mm, y down
/// as KiCad's runs, the footprint's anchor at the origin.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportPart {
    pub reference: String,
    /// Its package: a chip size or a footprint file's name.
    pub footprint: String,
    /// Its element's value or part number, when it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// `F.Cu` or `B.Cu`.
    pub layer: String,
    pub x: Real,
    pub y: Real,
    /// Degrees, counterclockwise as KiCad shows it.
    pub angle: Real,
    /// Its pads' nets, by pad number.
    pub pads: BTreeMap<String, String>,
}

const MM: Real = 1e-3;

/// A length in mm, short.
fn mm(v: Real) -> String {
    let text = format!("{:.6}", v / MM);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

/// A value with an SI prefix, as a part's value is written: `2.2p`,
/// `10k`, `47`.
pub fn engineering(v: Real) -> String {
    if v == 0.0 || !v.is_finite() {
        return format!("{v}");
    }
    let prefixes = ["f", "p", "n", "µ", "m", "", "k", "M", "G"];
    let power = ((v.abs().log10() / 3.0).floor() as i32).clamp(-5, 3);
    let scaled = v / 10f64.powi(3 * power);
    let text = format!("{:.3}", scaled);
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}{}", prefixes[(power + 5) as usize])
}

/// A board point as KiCad's: mm, y down.
fn xy(p: [Real; 2]) -> String {
    format!("(xy {} {})", mm(p[0]), mm(-p[1]))
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// A point well inside `area`: the middle of the widest run across it at
/// its middle height.
fn interior(area: &Area) -> [Real; 2] {
    let (low, high) = area
        .outer
        .iter()
        .fold((Real::INFINITY, Real::NEG_INFINITY), |(a, b), p| {
            (a.min(p[1]), b.max(p[1]))
        });
    // Off the middle, so that no edge lies along the line.
    let y = low + 0.500_37 * (high - low);
    let mut crossings: Vec<Real> = area
        .edges()
        .filter(|[a, b]| (a[1] > y) != (b[1] > y))
        .map(|[a, b]| a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]))
        .collect();
    crossings.sort_by(Real::total_cmp);
    crossings
        .as_chunks::<2>()
        .0
        .iter()
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .map(|[a, b]| [(a + b) / 2.0, y])
        .unwrap_or(area.outer[0])
}

/// The KiCad name of each copper layer, top down: `F.Cu`, `In1.Cu`…,
/// `B.Cu`.
fn kicad_layers(drawn: &Drawn) -> BTreeMap<String, String> {
    let copper: Vec<&str> = drawn
        .layers
        .iter()
        .filter(|layer| layer.copper)
        .map(|layer| layer.name.as_str())
        .collect();
    copper
        .iter()
        .enumerate()
        .map(|(k, name)| {
            let kicad = match k {
                0 => "F.Cu".to_owned(),
                k if k == copper.len() - 1 => "B.Cu".to_owned(),
                k => format!("In{k}.Cu"),
            };
            ((*name).to_owned(), kicad)
        })
        .collect()
}

/// Board `id` as KiCad files, from what it resolved to; `values` gives a
/// part's element value by its node.
pub fn export(
    definition: &ProjectDefinition,
    id: NodeId,
    drawn: &Drawn,
    values: &BTreeMap<NodeId, String>,
) -> Result<KicadExport, String> {
    let node = definition.geometry.get(id).ok_or("no such board")?;
    let name: String = node
        .name()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let kept = |owners: &[NodeId]| {
        owners.iter().all(|&id| {
            definition
                .geometry
                .get(id)
                .is_some_and(|node| node.enabled())
        })
    };
    let layers = kicad_layers(drawn);
    if layers.is_empty() {
        return Err("the board has no copper layer".into());
    }
    let outer =
        |layer: &str| matches!(layers.get(layer).map(String::as_str), Some("F.Cu" | "B.Cu"));
    let mut notes = Vec::new();
    let pieces: Vec<_> = drawn
        .copper
        .iter()
        .filter(|piece| kept(&piece.owners))
        .collect();
    if let Some(inner) = pieces
        .iter()
        .find(|piece| piece.pad.is_none() && !outer(&piece.layer))
    {
        return Err(format!(
            "'{}' is on inner layer {}: a footprint holds outer copper only",
            inner.name, inner.layer
        ));
    }
    let parts: Vec<NodeId> = drawn.parts.iter().map(|part| part.id).collect();

    let mut pads = String::new();
    let mut nets: Vec<String> = Vec::new();
    let mut unnamed = false;
    // Each net's copper on a layer, its parts' pads cut out, a pad a piece.
    let mut groups: BTreeMap<(String, String), Vec<Area>> = BTreeMap::new();
    let mut cut: BTreeMap<String, Vec<Area>> = BTreeMap::new();
    for piece in &pieces {
        let areas = areas_of(&piece.shape);
        if piece.pad.is_some() {
            cut.entry(piece.layer.clone()).or_default().extend(areas);
        } else {
            groups
                .entry((piece.layer.clone(), piece.net.clone()))
                .or_default()
                .extend(areas);
        }
    }
    for ((layer, net), areas) in &groups {
        let empty = Vec::new();
        let under = cut.get(layer).unwrap_or(&empty);
        let (copper, holes) = (Set::new(areas.clone()), Set::new(under.clone()));
        let given: Vec<&Area> = areas.iter().chain(under).collect();
        let merged = regions::boundary(&given, &|p| copper.contains(p) && !holes.contains(p));
        if net.is_empty() {
            unnamed = true;
        } else if !nets.contains(net) {
            nets.push(net.clone());
        }
        for area in &merged {
            let at = interior(area);
            let ring = regions::fractured(area);
            let mut points = String::new();
            for p in &ring {
                write!(points, " {}", xy([p[0] - at[0], p[1] - at[1]])).expect("a string");
            }
            writeln!(
                pads,
                "  (pad {} smd custom (at {} {}) (size 0.01 0.01) (layers {})\n    \
                 (options (clearance outline) (anchor circle))\n    \
                 (primitives (gr_poly (pts{points}) (width 0) (fill yes))))",
                quoted(net),
                mm(at[0]),
                mm(-at[1]),
                quoted(&layers[layer]),
            )
            .expect("a string");
        }
    }
    // Vias through the board as plated pads; a part's barrels are its own.
    let (top, bottom) = (
        layers
            .iter()
            .find(|(_, k)| *k == "F.Cu")
            .map(|(n, _)| n.clone()),
        layers
            .iter()
            .find(|(_, k)| *k == "B.Cu")
            .map(|(n, _)| n.clone()),
    );
    let mut blind = 0;
    for hole in drawn.holes.iter().filter(|hole| kept(&hole.owners)) {
        if parts.contains(&hole.id) {
            continue;
        }
        let through = [Some(&hole.from), Some(&hole.to)] == [top.as_ref(), bottom.as_ref()]
            || [Some(&hole.to), Some(&hole.from)] == [top.as_ref(), bottom.as_ref()];
        if !through {
            blind += 1;
            continue;
        }
        if hole.net.is_empty() {
            unnamed = true;
        } else if !nets.contains(&hole.net) {
            nets.push(hole.net.clone());
        }
        writeln!(
            pads,
            "  (pad {} thru_hole circle (at {} {}) (size {} {}) (drill {}) (layers \"*.Cu\"))",
            quoted(&hole.net),
            mm(hole.at[0]),
            mm(-hole.at[1]),
            mm(hole.size),
            mm(hole.size),
            mm(hole.drill),
        )
        .expect("a string");
    }
    if blind > 0 {
        notes.push(format!(
            "{blind} vias not through the board left out: a footprint's pads go through it all"
        ));
    }
    if unnamed {
        notes.push("copper without a net has a pad without a number, on no net".into());
    }
    nets.sort();

    // The outline: drawn on the fabrication layer, and kept free of the
    // board's own pours.
    let outline = drawn.outline.as_ref().map(loops).unwrap_or_default();
    let mut drawing = String::new();
    if let Some(ring) = outline.first() {
        let points: String = ring.iter().map(|p| format!(" {}", xy(*p))).collect();
        writeln!(
            drawing,
            "  (fp_poly (pts{points}) (stroke (width 0.1) (type solid)) (fill none) (layer \"F.Fab\"))"
        )
        .expect("a string");
        writeln!(
            drawing,
            "  (zone (net 0) (net_name \"\") (layers {}) (hatch edge 0.5)\n    \
             (connect_pads (clearance 0)) (min_thickness 0.25) (filled_areas_thickness no)\n    \
             (keepout (tracks allowed) (vias allowed) (pads allowed) (copperpour not_allowed) (footprints allowed))\n    \
             (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    \
             (polygon (pts{points})))",
            layers.values().map(|k| quoted(k)).collect::<Vec<_>>().join(" ")
        )
        .expect("a string");
    }
    let footprint = format!(
        "(footprint {name_q}\n  (version 20240108)\n  (generator \"odezva\")\n  (layer \"F.Cu\")\n  \
         (descr {descr})\n  \
         (property \"Reference\" \"REF**\" (at 0 -1 0) (layer \"F.SilkS\") (effects (font (size 1 1) (thickness 0.15))))\n  \
         (property \"Value\" {name_q} (at 0 1 0) (layer \"F.Fab\") (effects (font (size 1 1) (thickness 0.15))))\n  \
         (attr smd exclude_from_bom)\n{drawing}{pads})\n",
        name_q = quoted(&name),
        descr = quoted("A drawn board's copper from Odezva: a pad per net and piece"),
    );

    // The parts, in the footprint's frame.
    let mut listed = Vec::new();
    for part in &drawn.parts {
        if !definition
            .geometry
            .get(part.id)
            .is_some_and(|node| node.enabled())
        {
            continue;
        }
        let pads = match definition.geometry.get(part.id).map(|node| node.kind()) {
            Some(crate::data::node::NodeKind::BoardPart {
                footprint: Some(footprint),
            }) => footprint.pads.clone(),
            _ => BTreeMap::new(),
        };
        listed.push(ExportPart {
            reference: part.reference.clone(),
            footprint: part.package.clone(),
            value: values.get(&part.id).cloned(),
            layer: layers
                .get(&part.layer)
                .cloned()
                .unwrap_or_else(|| part.layer.clone()),
            x: part.at[0] / MM,
            y: -part.at[1] / MM,
            angle: part.angle.to_degrees(),
            pads,
        });
    }
    if !listed.is_empty() {
        notes.push(match listed.len() {
            1 => "1 part to place as a footprint of its own, listed in parts".to_owned(),
            n => format!("{n} parts to place as footprints of their own, listed in parts"),
        });
    }
    Ok(KicadExport {
        file_name: format!("{name}.kicad_mod"),
        footprint,
        symbol_file_name: format!("{name}.kicad_sym"),
        symbol: symbol(&name, &nets),
        parts: listed,
        notes,
    })
}

/// A symbol library of one symbol, `name`, a pin per net: half on the
/// left, half on the right, named and numbered by the net.
fn symbol(name: &str, nets: &[String]) -> String {
    let font = "(effects (font (size 1.27 1.27)))";
    let left = nets.len().div_ceil(2);
    let rows = left.max(1) as Real;
    let top = 2.54 * (rows / 2.0).ceil() + 1.27;
    let mut pins = String::new();
    for (k, net) in nets.iter().enumerate() {
        let (side, row) = if k < left { (-1.0, k) } else { (1.0, k - left) };
        let y = top - 2.54 * (row as Real + 1.0);
        writeln!(
            pins,
            "      (pin passive line (at {} {} {}) (length 2.54) (name {net} {font}) (number {net} {font}))",
            mm(side * 10.16 * MM),
            mm(y * MM),
            if side < 0.0 { 0 } else { 180 },
            net = quoted(net),
        )
        .expect("a string");
    }
    let bottom = top - 2.54 * (rows + 1.0);
    let q = quoted(name);
    format!(
        "(kicad_symbol_lib\n  (version 20231120)\n  (generator \"odezva\")\n  \
         (symbol {q} (exclude_from_sim no) (in_bom no) (on_board yes)\n    \
         (property \"Reference\" \"U\" (at 0 {ref_y} 0) {font})\n    \
         (property \"Value\" {q} (at 0 {val_y} 0) {font})\n    \
         (property \"Footprint\" {q} (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))\n    \
         (property \"Datasheet\" \"\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))\n    \
         (property \"Description\" \"A drawn board from Odezva, a pin per net\" (at 0 0 0) (effects (font (size 1.27 1.27)) (hide yes)))\n    \
         (symbol {inner0}\n      \
         (rectangle (start -7.62 {top}) (end 7.62 {bottom}) (stroke (width 0.254) (type default)) (fill (type background))))\n    \
         (symbol {inner1}\n{pins}    )))\n",
        ref_y = mm((top + 1.27) * MM),
        val_y = mm((bottom - 1.27) * MM),
        top = mm(top * MM),
        bottom = mm(bottom * MM),
        inner0 = quoted(&format!("{name}_0_1")),
        inner1 = quoted(&format!("{name}_1_1")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_short_and_y_turns_over() {
        assert_eq!(mm(1.5e-3), "1.5");
        assert_eq!(mm(-0.0), "0");
        assert_eq!(xy([1e-3, 2e-3]), "(xy 1 -2)");
        assert_eq!(quoted("a\"b"), "\"a\\\"b\"");
        assert_eq!(engineering(2.2e-12), "2.2p");
        assert_eq!(engineering(10e3), "10k");
        assert_eq!(engineering(47.0), "47");
    }

    #[test]
    fn an_interior_point_is_inside_a_ring_with_a_notch() {
        // A U: its middle is the notch.
        let u = Area::of(vec![
            [0.0, 0.0],
            [3.0, 0.0],
            [3.0, 3.0],
            [2.0, 3.0],
            [2.0, 1.0],
            [1.0, 1.0],
            [1.0, 3.0],
            [0.0, 3.0],
        ]);
        assert!(u.contains(interior(&u)));
    }

    #[test]
    fn a_symbol_has_a_pin_per_net() {
        let text = symbol("match", &["GND".into(), "RF_IN".into(), "RF_OUT".into()]);
        assert_eq!(text.matches("(pin passive").count(), 3);
        assert!(text.contains("(number \"RF_OUT\""));
        assert!(text.contains("(in_bom no)"));
    }
}
