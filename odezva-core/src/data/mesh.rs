//! Triangle meshes in the geometry tree: an STL file's triangles kept in
//! the project by their hash, and the solid they bound.
//!
//! A mesh keeps the file's numbers: its node's `scale` takes them to the
//! project's length unit, and its transform places it.

use crate::{Real, data::facets::Facet};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, OnceLock},
};

/// Triangles over shared vertices, as a file gives them.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TriangleMesh {
    pub vertices: Vec<[f32; 3]>,
    /// Each triangle's three vertices, counterclockwise seen from outside
    /// when the file is consistent.
    pub triangles: Vec<[u32; 3]>,
    #[serde(skip)]
    #[cfg_attr(feature = "openapi", schema(ignore))]
    index: OnceLock<Index>,
}

impl PartialEq for TriangleMesh {
    fn eq(&self, other: &Self) -> bool {
        self.vertices == other.vertices && self.triangles == other.triangles
    }
}

/// A mesh shared rather than copied as projects and models are.
#[derive(Debug, Clone, PartialEq)]
pub struct MeshData(pub Arc<TriangleMesh>);

impl Serialize for MeshData {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for MeshData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        TriangleMesh::deserialize(deserializer).map(|mesh| MeshData(Arc::new(mesh)))
    }
}

#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for MeshData {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        utoipa::openapi::Ref::from_schema_name("TriangleMesh").into()
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for MeshData {
    fn schemas(
        schemas: &mut Vec<(
            String,
            utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>,
        )>,
    ) {
        schemas.push((
            "TriangleMesh".into(),
            <TriangleMesh as utoipa::PartialSchema>::schema(),
        ));
        <TriangleMesh as utoipa::ToSchema>::schemas(schemas);
    }
}

/// A mesh file the project keeps: its name, for people, and its triangles.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshFile {
    pub name: String,
    pub mesh: MeshData,
}

/// The project's mesh files, by [`TriangleMesh::hash`].
pub type MeshFiles = BTreeMap<String, MeshFile>;

/// An STL file to import as a new mesh node: its text, or any STL as
/// base64.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshImport {
    /// The new node's name.
    pub name: String,
    /// The file's name, for people: `horn.stl`.
    pub file_name: String,
    #[serde(flatten)]
    pub content: MeshContent,
    /// The node to put it in, by id or path; absent, the top.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<crate::data::node::NodeRef>,
    /// Its material; absent, PEC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<crate::data::material::MaterialId>,
    /// The project's length units per unit of the file; absent, 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<String>,
}

/// An STL file's content: ASCII STL as `text`, or any STL as `base64`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeshContent {
    Text(String),
    Base64(String),
}

impl MeshContent {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        match self {
            MeshContent::Text(text) => Ok(text.clone().into_bytes()),
            MeshContent::Base64(text) => base64(text),
        }
    }
}

/// A mesh node's new file, its settings kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshReimport {
    pub file_name: String,
    #[serde(flatten)]
    pub content: MeshContent,
}

/// What an import or re-import did.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshImported {
    pub node: crate::data::node::NodeId,
    /// What the file had that the mesh leaves out or cannot use.
    pub notes: Vec<String>,
}

/// A mesh node's triangles as the GUI shows them, in the file's units.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeshView {
    /// The file's name.
    pub name: String,
    /// x, y, z of each vertex in turn.
    pub vertices: Vec<f32>,
    /// Three vertex indices per triangle.
    pub triangles: Vec<u32>,
    /// Whether it bounds a solid: each edge joins two triangles, turned
    /// opposite ways.
    pub closed: bool,
    pub notes: Vec<String>,
}

/// The holes and folds that keep a mesh from bounding a solid.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Defects {
    /// Edges of one triangle only.
    pub open: usize,
    /// Edges of three triangles or more.
    pub branching: usize,
    /// Edges whose two triangles both run along it the same way.
    pub flipped: usize,
}

impl Defects {
    pub fn closed(&self) -> bool {
        *self == Defects::default()
    }

    /// Why it does not bound a solid; empty when it does.
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.open > 0 {
            notes.push(format!(
                "{} edges have a triangle on one side only: the mesh has holes",
                self.open
            ));
        }
        if self.branching > 0 {
            notes.push(format!(
                "{} edges join three triangles or more",
                self.branching
            ));
        }
        if self.flipped > 0 {
            notes.push(format!(
                "{} edges join triangles turned opposite ways",
                self.flipped
            ));
        }
        notes
    }
}

impl TriangleMesh {
    pub fn new(vertices: Vec<[f32; 3]>, triangles: Vec<[u32; 3]>) -> Self {
        Self {
            vertices,
            triangles,
            index: OnceLock::new(),
        }
    }

    /// Its key in the project: the 64-bit FNV-1a hash of its numbers, in
    /// hex.
    pub fn hash(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |bytes: [u8; 4]| {
            for byte in bytes {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        eat((self.vertices.len() as u32).to_le_bytes());
        for vertex in &self.vertices {
            vertex.iter().for_each(|v| eat(v.to_le_bytes()));
        }
        for triangle in &self.triangles {
            triangle.iter().for_each(|v| eat(v.to_le_bytes()));
        }
        format!("{hash:016x}")
    }

    pub fn vertex(&self, k: u32) -> [Real; 3] {
        self.vertices[k as usize].map(Real::from)
    }

    pub fn corners(&self, triangle: &[u32; 3]) -> [[Real; 3]; 3] {
        triangle.map(|k| self.vertex(k))
    }

    pub fn bounds(&self) -> ([Real; 3], [Real; 3]) {
        let mut min = [Real::INFINITY; 3];
        let mut max = [Real::NEG_INFINITY; 3];
        for k in 0..self.vertices.len() {
            let p = self.vertex(k as u32);
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        (min, max)
    }

    pub fn defects(&self) -> Defects {
        // Per edge, its triangles and the sum of the ways they run along it.
        let mut edges: HashMap<(u32, u32), (usize, i32)> = HashMap::new();
        for triangle in &self.triangles {
            for k in 0..3 {
                let (a, b) = (triangle[k], triangle[(k + 1) % 3]);
                let entry = edges.entry((a.min(b), a.max(b))).or_default();
                entry.0 += 1;
                entry.1 += if a < b { 1 } else { -1 };
            }
        }
        let mut defects = Defects::default();
        for (count, ways) in edges.into_values() {
            match count {
                1 => defects.open += 1,
                2 if ways != 0 => defects.flipped += 1,
                2 => {}
                _ => defects.branching += 1,
            }
        }
        defects
    }

    /// Whether `p`, in the mesh's own coordinates, lies inside it or on
    /// it: by the crossings of rays along x, y and z, each ray that grazes
    /// an edge left out of the vote.
    pub fn contains(&self, p: [Real; 3]) -> bool {
        let index = self.index.get_or_init(|| Index::new(self));
        let (min, max) = (index.min, index.max);
        if (0..3).any(|axis| {
            p[axis] < min[axis] - index.tolerance || p[axis] > max[axis] + index.tolerance
        }) {
            return false;
        }
        // A ray that grazes an edge moves aside by a hair, a few ways,
        // until one passes clear.
        const ASIDE: [[Real; 2]; 4] = [
            [0.0, 0.0],
            [0.754_877_666, 0.569_840_291],
            [-0.297_133_101, 0.881_373_587],
            [0.414_213_562, -0.732_050_808],
        ];
        let mut votes = [0; 2];
        for axis in 0..3 {
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            for (k, aside) in ASIDE.iter().enumerate() {
                let mut q = p;
                q[u] += aside[0] * 1e3 * index.tolerance;
                q[v] += aside[1] * 1e3 * index.tolerance;
                match index.crossings(self, axis, q) {
                    Crossing::Surface if k == 0 => return true,
                    Crossing::Surface | Crossing::Grazing => continue,
                    Crossing::Count(n) => {
                        votes[n % 2] += 1;
                        break;
                    }
                }
            }
        }
        votes[1] > votes[0]
    }

    /// Its triangles as facets, flat.
    pub fn facets(&self) -> Vec<Facet> {
        self.triangles
            .iter()
            .filter_map(|triangle| {
                let corners = self.corners(triangle);
                let normal = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
                let length = norm(normal);
                (length > 0.0).then(|| Facet {
                    corners,
                    at: std::array::from_fn(|i| {
                        (corners[0][i] + corners[1][i] + corners[2][i]) / 3.0
                    }),
                    normal: normal.map(|v| v / length),
                    shape: [[0.0; 3]; 3],
                })
            })
            .collect()
    }
}

/// What a ray from a point meets.
enum Crossing {
    /// The point lies on a triangle.
    Surface,
    /// How many triangles it crosses.
    Count(usize),
    /// It passes within a hair of a triangle's edge, so its count may be
    /// off by one.
    Grazing,
}

/// Per axis, the triangles over each cell of a grid across the other two
/// axes, for the rays along it.
#[derive(Debug, Clone)]
struct Index {
    min: [Real; 3],
    max: [Real; 3],
    tolerance: Real,
    cells: usize,
    grids: [Vec<Vec<u32>>; 3],
}

impl Index {
    fn new(mesh: &TriangleMesh) -> Self {
        let (min, max) = mesh.bounds();
        let size = (0..3).map(|a| max[a] - min[a]).fold(0.0, Real::max);
        let cells = ((mesh.triangles.len() as Real).sqrt() as usize).clamp(1, 512);
        let mut grids: [Vec<Vec<u32>>; 3] = Default::default();
        for (axis, grid) in grids.iter_mut().enumerate() {
            *grid = vec![Vec::new(); cells * cells];
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let cell = |w: usize, x: Real| -> usize {
                let span = max[w] - min[w];
                if span <= 0.0 {
                    return 0;
                }
                (((x - min[w]) / span * cells as Real) as usize).min(cells - 1)
            };
            for (k, triangle) in mesh.triangles.iter().enumerate() {
                let corners = mesh.corners(triangle);
                let low = |w: usize| corners.iter().map(|c| c[w]).fold(Real::INFINITY, Real::min);
                let high = |w: usize| {
                    corners
                        .iter()
                        .map(|c| c[w])
                        .fold(Real::NEG_INFINITY, Real::max)
                };
                for i in cell(u, low(u) - 1e-9 * size)..=cell(u, high(u) + 1e-9 * size) {
                    for j in cell(v, low(v) - 1e-9 * size)..=cell(v, high(v) + 1e-9 * size) {
                        grid[i * cells + j].push(k as u32);
                    }
                }
            }
        }
        Self {
            min,
            max,
            tolerance: 1e-9 * size,
            cells,
            grids,
        }
    }

    /// The triangles a ray from `p` towards +`axis` crosses.
    fn crossings(&self, mesh: &TriangleMesh, axis: usize, p: [Real; 3]) -> Crossing {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let cell = |w: usize| -> usize {
            let span = self.max[w] - self.min[w];
            if span <= 0.0 {
                return 0;
            }
            (((p[w] - self.min[w]) / span * self.cells as Real).max(0.0) as usize)
                .min(self.cells - 1)
        };
        let (mut count, mut grazing) = (0, false);
        for &k in &self.grids[axis][cell(u) * self.cells + cell(v)] {
            let corners = mesh.corners(&mesh.triangles[k as usize]);
            let q = corners.map(|c| [c[u] - p[u], c[v] - p[v]]);
            let area = q[0][0] * (q[1][1] - q[2][1])
                + q[1][0] * (q[2][1] - q[0][1])
                + q[2][0] * (q[0][1] - q[1][1]);
            let side = |a: [Real; 2], b: [Real; 2]| a[0] * b[1] - a[1] * b[0];
            let edges = [side(q[0], q[1]), side(q[1], q[2]), side(q[2], q[0])];
            // Whether the ray passes within a hair of an edge.
            let near = (0..3).any(|e| {
                let (a, b) = (q[e], q[(e + 1) % 3]);
                let d = [b[0] - a[0], b[1] - a[1]];
                let length = d[0] * d[0] + d[1] * d[1];
                let t = if length > 0.0 {
                    (-(a[0] * d[0] + a[1] * d[1]) / length).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (a[0] + t * d[0]).hypot(a[1] + t * d[1]) <= self.tolerance
            });
            let inside = edges.iter().all(|&e| e * area > 0.0);
            if !inside && !near {
                continue;
            }
            // Barycentric weights of the ray's foot, for where it meets
            // the triangle's plane.
            if area.abs() <= self.tolerance * self.tolerance {
                // Edge-on: the ray runs in its plane, or misses it.
                if near {
                    grazing = true;
                }
                continue;
            }
            let weights = [edges[1] / area, edges[2] / area, edges[0] / area];
            let at: Real = (0..3).map(|i| weights[i] * corners[i][axis]).sum();
            if (at - p[axis]).abs() <= self.tolerance && (inside || near) {
                return Crossing::Surface;
            }
            if near {
                grazing = true;
            }
            if inside && at > p[axis] {
                count += 1;
            }
        }
        if grazing {
            Crossing::Grazing
        } else {
            Crossing::Count(count)
        }
    }
}

/// The triangles of an STL file, binary or ASCII, vertices shared where
/// equal; triangles with two equal corners or no area are dropped, with a
/// note.
pub fn read_stl(bytes: &[u8]) -> Result<(TriangleMesh, Vec<String>), String> {
    let corners = if is_binary(bytes) {
        binary_triangles(bytes)
    } else {
        ascii_triangles(bytes)?
    };
    if corners.is_empty() {
        return Err("the file has no triangles".into());
    }
    let mut vertices = Vec::new();
    let mut known: HashMap<[u32; 3], u32> = HashMap::new();
    let mut triangles = Vec::with_capacity(corners.len());
    let mut dropped = 0;
    for triangle in corners {
        let indices = triangle.map(|p| {
            // -0 and 0 are one point.
            let p = p.map(|x| if x == 0.0 { 0.0 } else { x });
            *known.entry(p.map(f32::to_bits)).or_insert_with(|| {
                vertices.push(p);
                (vertices.len() - 1) as u32
            })
        });
        let [a, b, c] = indices.map(|k| vertices[k as usize].map(Real::from));
        if indices[0] == indices[1]
            || indices[1] == indices[2]
            || indices[2] == indices[0]
            || norm(cross(sub(b, a), sub(c, a))) == 0.0
        {
            dropped += 1;
            continue;
        }
        triangles.push(indices);
    }
    if triangles.is_empty() {
        return Err("the file's triangles all have no area".into());
    }
    let mut notes = Vec::new();
    if dropped > 0 {
        notes.push(format!("{dropped} triangles of no area were left out"));
    }
    Ok((TriangleMesh::new(vertices, triangles), notes))
}

/// A binary STL: an 80-byte header, a count, and 50 bytes per triangle.
/// Some binary files begin with `solid` as ASCII ones do, so the size
/// decides.
fn is_binary(bytes: &[u8]) -> bool {
    if bytes.len() < 84 {
        return false;
    }
    let count = u32::from_le_bytes(bytes[80..84].try_into().expect("4 bytes")) as usize;
    count.checked_mul(50).and_then(|n| n.checked_add(84)) == Some(bytes.len())
}

fn binary_triangles(bytes: &[u8]) -> Vec<[[f32; 3]; 3]> {
    let (records, _) = bytes[84..].as_chunks::<50>();
    records
        .iter()
        .map(|record| {
            let float =
                |at: usize| f32::from_le_bytes(record[at..at + 4].try_into().expect("4 bytes"));
            // The normal first, then three corners.
            std::array::from_fn(|corner| {
                std::array::from_fn(|axis| float(12 + 12 * corner + 4 * axis))
            })
        })
        .collect()
}

fn ascii_triangles(bytes: &[u8]) -> Result<Vec<[[f32; 3]; 3]>, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "the file is neither binary STL nor text".to_owned())?;
    let mut words = text.split_ascii_whitespace();
    match words.next() {
        Some(word) if word.eq_ignore_ascii_case("solid") => {}
        _ => {
            return Err(
                "the file is neither binary STL nor ASCII STL, which begins with 'solid'".into(),
            );
        }
    }
    let mut triangles = Vec::new();
    let mut corners: Vec<[f32; 3]> = Vec::with_capacity(3);
    let mut facets = 0;
    while let Some(word) = words.next() {
        if word.eq_ignore_ascii_case("vertex") {
            let mut point = [0.0; 3];
            for value in &mut point {
                let word = words
                    .next()
                    .ok_or_else(|| format!("facet {}: a vertex ends early", facets + 1))?;
                *value = word
                    .parse()
                    .map_err(|_| format!("facet {}: '{word}' is no number", facets + 1))?;
            }
            corners.push(point);
        } else if word.eq_ignore_ascii_case("endfacet") {
            facets += 1;
            if corners.len() != 3 {
                return Err(format!(
                    "facet {facets} has {} vertices, not 3",
                    corners.len()
                ));
            }
            triangles.push([corners[0], corners[1], corners[2]]);
            corners.clear();
        }
    }
    Ok(triangles)
}

/// Standard base64, padding and whitespace allowed.
pub fn base64(text: &str) -> Result<Vec<u8>, String> {
    let value = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    };
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text.bytes() {
        if c.is_ascii_whitespace() || c == b'=' {
            continue;
        }
        let v = value(c).ok_or_else(|| format!("'{}' is not base64", c as char))?;
        buffer = buffer << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

pub fn view(file: &MeshFile) -> MeshView {
    let mesh = &file.mesh.0;
    MeshView {
        name: file.name.clone(),
        vertices: mesh.vertices.iter().flatten().copied().collect(),
        triangles: mesh.triangles.iter().flatten().copied().collect(),
        closed: mesh.defects().closed(),
        notes: mesh.defects().notes(),
    }
}

fn sub(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn cross(a: [Real; 3], b: [Real; 3]) -> [Real; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [Real; 3]) -> Real {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

#[cfg(test)]
mod tests;
