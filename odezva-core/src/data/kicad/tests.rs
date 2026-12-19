use super::*;

const SAMPLE: &str = include_str!("sample.kicad_pcb");

fn near(a: [f64; 2], b: [f64; 2]) -> bool {
    distance(a, b) < 1e-9
}

#[test]
fn the_sample_reads_with_its_stackup_outline_and_copper() {
    let board = read(SAMPLE).unwrap();
    assert_eq!(board.copper_layers(), ["F.Cu", "B.Cu"]);
    let heights = board.heights();
    assert_eq!(heights["B.Cu"], 0.0);
    assert!((heights["F.Cu"] - 1.6).abs() < 1e-12);
    let Layer::Dielectric { epsilon_r, .. } = &board.stack[1] else {
        panic!("a dielectric between the copper layers");
    };
    assert_eq!(*epsilon_r, 4.3);

    // The rectangle, then the cutout a line and an arc close.
    assert_eq!(board.outline.len(), 2, "{:?}", board.notes);
    assert_eq!(board.outline[0].len(), 4);
    let cutout = &board.outline[1];
    assert_eq!(cutout.len(), 2);
    assert!(
        cutout
            .iter()
            .any(|v| v.through.is_some_and(|t| near(t, [112.0, 123.0])))
    );

    let of = |source: &str| {
        board
            .copper
            .iter()
            .filter(|copper| copper.source == source)
            .collect::<Vec<_>>()
    };
    assert_eq!(of("track").len(), 2);
    assert_eq!(of("track")[0].net, "/RF");
    assert_eq!(of("zone").len(), 1);
    assert_eq!(of("zone")[0].layer, "B.Cu");
    // A via's pad on both layers, its barrel between them.
    assert_eq!(of("via").len(), 2);
    assert_eq!(board.barrels.len(), 2);
    assert_eq!(board.barrels[0].net, "GND");
    // The pin's pad on both layers, its hole plated; the bare hole apart.
    assert_eq!(of("pad J1.1").len(), 2);
    assert_eq!(board.holes.len(), 1);
    assert!(near(board.holes[0].0, [108.0, 115.0]));
    // The antenna's copper, turned half round about its origin.
    let antenna = of("copper AE1");
    let Shape::Polygon { points } = &antenna[0].shape else {
        panic!("a polygon");
    };
    assert!(near(points[1].at, [125.0, 120.0]), "{:?}", points[1].at);
}

#[test]
fn pads_sit_where_their_footprint_turns_them() {
    let board = read(SAMPLE).unwrap();
    let c1 = board
        .footprints
        .iter()
        .find(|f| f.reference == "C1")
        .unwrap();
    // Turned 90° counterclockwise on screen, y down: the offset (−0.48, 0)
    // goes to (0, 0.48).
    assert!(
        near(c1.pads[0].center, [120.0, 110.48]),
        "{:?}",
        c1.pads[0].center
    );
    assert!(near(c1.pads[1].center, [120.0, 109.52]));
    assert_eq!(c1.pads[0].net, "/RF");
    assert_eq!(component(c1), Some(('C', 10e-12)));
    let r1 = board
        .footprints
        .iter()
        .find(|f| f.reference == "R1")
        .unwrap();
    assert_eq!(component(r1), Some(('R', 0.0)));
}

#[test]
fn values_read_with_their_prefixes() {
    let value = |text: &str| si_value(text);
    assert_eq!(value("10k"), Some((10e3, None)));
    assert_eq!(value("4k7"), Some((4700.0, None)));
    assert_eq!(value("4R7"), Some((4.7, Some('R'))));
    assert_eq!(value("2.2nH"), Some((2.2e-9, Some('H'))));
    assert_eq!(value("100nF 50V"), Some((100e-9, Some('F'))));
    assert_eq!(value("1meg"), Some((1e6, None)));
    assert_eq!(value("DNP"), None);
}

#[test]
fn old_and_foreign_files_are_refused() {
    assert!(
        read("(kicad_pcb (version 20171130))")
            .unwrap_err()
            .contains("KiCad 6")
    );
    assert!(
        read("(module x)")
            .unwrap_err()
            .contains("not a KiCad board")
    );
}
