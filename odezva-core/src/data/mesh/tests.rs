use super::*;

/// A unit cube's twelve triangles, outward, as ASCII STL.
fn cube_text() -> String {
    let p = |x: u8, y: u8, z: u8| [x as f32, y as f32, z as f32];
    let quads = [
        [p(0, 0, 0), p(0, 1, 0), p(1, 1, 0), p(1, 0, 0)],
        [p(0, 0, 1), p(1, 0, 1), p(1, 1, 1), p(0, 1, 1)],
        [p(0, 0, 0), p(1, 0, 0), p(1, 0, 1), p(0, 0, 1)],
        [p(0, 1, 0), p(0, 1, 1), p(1, 1, 1), p(1, 1, 0)],
        [p(0, 0, 0), p(0, 0, 1), p(0, 1, 1), p(0, 1, 0)],
        [p(1, 0, 0), p(1, 1, 0), p(1, 1, 1), p(1, 0, 1)],
    ];
    let mut text = String::from("solid cube\n");
    for q in quads {
        for t in [[0, 1, 2], [0, 2, 3]] {
            text.push_str("  facet normal 0 0 0\n    outer loop\n");
            for k in t {
                let [x, y, z] = q[k];
                text.push_str(&format!("      vertex {x} {y} {z}\n"));
            }
            text.push_str("    endloop\n  endfacet\n");
        }
    }
    text.push_str("endsolid cube\n");
    text
}

fn binary(triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
    let mut bytes = b"solid but binary".to_vec();
    bytes.resize(80, 0);
    bytes.extend((triangles.len() as u32).to_le_bytes());
    for triangle in triangles {
        bytes.extend([0u8; 12]);
        for corner in triangle {
            for v in corner {
                bytes.extend(v.to_le_bytes());
            }
        }
        bytes.extend([0u8; 2]);
    }
    bytes
}

#[test]
fn an_ascii_and_a_binary_cube_are_one_mesh() {
    let (ascii, notes) = read_stl(cube_text().as_bytes()).unwrap();
    assert!(notes.is_empty());
    assert_eq!((ascii.vertices.len(), ascii.triangles.len()), (8, 12));
    assert!(ascii.defects().closed(), "{:?}", ascii.defects());
    let corners: Vec<[[f32; 3]; 3]> = ascii
        .triangles
        .iter()
        .map(|t| t.map(|k| ascii.vertices[k as usize]))
        .collect();
    let (from_binary, _) = read_stl(&binary(&corners)).unwrap();
    assert_eq!(from_binary, ascii);
    assert_eq!(from_binary.hash(), ascii.hash());
}

#[test]
fn a_cube_holds_its_inside_and_its_faces() {
    let (cube, _) = read_stl(cube_text().as_bytes()).unwrap();
    assert!(cube.contains([0.5, 0.5, 0.5]));
    assert!(cube.contains([0.1, 0.9, 0.3]));
    // On a face, an edge and a corner, and along the diagonals, which
    // the triangles' own edges cross.
    assert!(cube.contains([0.5, 0.5, 1.0]));
    assert!(cube.contains([1.0, 0.5, 1.0]));
    assert!(cube.contains([0.0, 0.0, 0.0]));
    assert!(cube.contains([0.25, 0.25, 0.25]));
    assert!(!cube.contains([1.5, 0.5, 0.5]));
    assert!(!cube.contains([0.5, 0.5, -0.01]));
    assert!(!cube.contains([0.25, 0.25, 1.25]));
}

#[test]
fn a_faceted_ball_holds_what_its_facets_bound() {
    // A UV ball of radius 1: points well inside and well outside, many
    // on its triangles' edges' planes.
    let (rings, around) = (24, 48);
    let point = |i: usize, j: usize| {
        if i == 0 || i == rings {
            return [0.0, 0.0, if i == 0 { 1.0 } else { -1.0 }];
        }
        let j = j % around;
        let theta = std::f32::consts::PI * i as f32 / rings as f32;
        let phi = std::f32::consts::TAU * j as f32 / around as f32;
        [
            theta.sin() * phi.cos(),
            theta.sin() * phi.sin(),
            theta.cos(),
        ]
    };
    let mut triangles = Vec::new();
    for i in 0..rings {
        for j in 0..around {
            let [a, b, c, d] = [
                point(i, j),
                point(i + 1, j),
                point(i + 1, j + 1),
                point(i, j + 1),
            ];
            triangles.push([a, b, c]);
            triangles.push([a, c, d]);
        }
    }
    let (ball, notes) = read_stl(&binary(&triangles)).unwrap();
    // The poles' triangles of no area.
    assert_eq!(notes.len(), 1);
    assert!(ball.defects().closed(), "{:?}", ball.defects());
    let mut wrong = 0;
    for k in 0..2000 {
        let r = 0.05 + 1.9 * (k as Real * 0.618_034).fract();
        let u = (k as Real * 0.414_213).fract() * 2.0 - 1.0;
        let phi = (k as Real * 0.732_05).fract() * std::f64::consts::TAU;
        // Along the axes and in the grid's planes too.
        let (u, phi) = if k % 7 == 0 { (0.0, 0.0) } else { (u, phi) };
        let s = (1.0 - u * u).sqrt();
        let p = [r * s * phi.cos(), r * s * phi.sin(), r * u];
        if (r - 1.0).abs() > 0.02 && ball.contains(p) != (r < 1.0) {
            wrong += 1;
        }
    }
    assert_eq!(wrong, 0);
}

#[test]
fn holes_and_flips_are_found() {
    let (cube, _) = read_stl(cube_text().as_bytes()).unwrap();
    let mut open = cube.clone();
    open.triangles.pop();
    assert_eq!(
        open.defects(),
        Defects {
            open: 3,
            ..Default::default()
        }
    );
    let mut flipped = cube.clone();
    flipped.triangles[0].swap(1, 2);
    assert_eq!(flipped.defects().flipped, 3);
    assert!(!flipped.defects().notes().is_empty());
}

#[test]
fn files_that_are_no_stl_are_refused() {
    assert!(read_stl(b"hello").is_err());
    assert!(
        read_stl(
            b"solid x\nfacet\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nendloop\nendfacet\nendsolid"
        )
        .is_err()
    );
    assert!(read_stl(b"solid empty\nendsolid empty\n").is_err());
}

#[test]
fn base64_reads_with_and_without_padding() {
    assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
    assert_eq!(base64("aGVsbG8").unwrap(), b"hello");
    assert_eq!(base64("aGVs\nbG8h").unwrap(), b"hello!");
    assert!(base64("a$").is_err());
}
