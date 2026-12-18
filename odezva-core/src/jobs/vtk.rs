//! VTK XML files of field results, for ParaView, VisIt and PyVista: a
//! rectilinear grid (`.vtr`) or a surface's polydata (`.vtp`) per snapshot
//! or frame, raw binary appended, and
//! for a series a `.pvd` collection of its frames, packed in a zip. See
//! `book/src/design/field-views-3d.md`.

use std::fmt::Write;

/// The point arrays of one grid.
pub struct VtkGrid<'a> {
    /// Coordinates along x, y and z, m; one point along an axis the result
    /// does not have.
    pub axes: [&'a [f64]; 3],
}

/// One point array: `values` in the result's order (x outer, z inner),
/// `components` per point.
pub struct PointArray {
    pub name: String,
    pub components: usize,
    pub values: PointValues,
}

pub enum PointValues {
    /// Float64 values, `components` interleaved per point.
    Float(Vec<f64>),
    /// Int32 values, one per point.
    Int(Vec<i32>),
}

impl VtkGrid<'_> {
    fn counts(&self) -> [usize; 3] {
        self.axes.map(<[f64]>::len)
    }

    /// The `.vtr` file of `arrays` over the grid; `vectors` names the array
    /// ParaView takes as the vectors, `time` the frame's time, s.
    pub fn write(
        &self,
        arrays: &[PointArray],
        vectors: Option<&str>,
        time: Option<f64>,
    ) -> Vec<u8> {
        let [nx, ny, nz] = self.counts();
        let extent = format!("0 {} 0 {} 0 {}", nx - 1, ny - 1, nz - 1);
        let mut xml = String::new();
        let mut appended: Vec<u8> = Vec::new();
        let mut entry = |xml: &mut String,
                         kind: &str,
                         name: &str,
                         components: usize,
                         bytes: &[u8]| {
            let _ = writeln!(
                xml,
                r#"      <DataArray type="{kind}" Name="{name}" NumberOfComponents="{components}" format="appended" offset="{}"/>"#,
                appended.len()
            );
            appended.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            appended.extend_from_slice(bytes);
        };

        let _ = writeln!(xml, r#"<?xml version="1.0"?>"#);
        let _ = writeln!(
            xml,
            r#"<VTKFile type="RectilinearGrid" version="1.0" byte_order="LittleEndian" header_type="UInt64">"#
        );
        let _ = writeln!(xml, r#"  <RectilinearGrid WholeExtent="{extent}">"#);
        if let Some(time) = time {
            let _ = writeln!(xml, r#"    <FieldData>"#);
            let _ = writeln!(
                xml,
                r#"      <DataArray type="Float64" Name="TimeValue" NumberOfTuples="1" format="ascii">{time:e}</DataArray>"#
            );
            let _ = writeln!(xml, r#"    </FieldData>"#);
        }
        let _ = writeln!(xml, r#"    <Piece Extent="{extent}">"#);
        match vectors {
            Some(name) => {
                let _ = writeln!(xml, r#"    <PointData Vectors="{name}">"#);
            }
            None => {
                let _ = writeln!(xml, r#"    <PointData>"#);
            }
        }
        for array in arrays {
            match &array.values {
                PointValues::Float(values) => {
                    let bytes = reorder(values, array.components, [nx, ny, nz], f64::to_le_bytes);
                    entry(&mut xml, "Float64", &array.name, array.components, &bytes);
                }
                PointValues::Int(values) => {
                    let bytes = reorder(values, 1, [nx, ny, nz], i32::to_le_bytes);
                    entry(&mut xml, "Int32", &array.name, 1, &bytes);
                }
            }
        }
        let _ = writeln!(xml, r#"    </PointData>"#);
        let _ = writeln!(xml, r#"    <Coordinates>"#);
        for (axis, name) in self.axes.iter().zip(["x", "y", "z"]) {
            let bytes: Vec<u8> = axis.iter().flat_map(|v| v.to_le_bytes()).collect();
            entry(&mut xml, "Float64", name, 1, &bytes);
        }
        let _ = writeln!(xml, r#"    </Coordinates>"#);
        let _ = writeln!(xml, r#"    </Piece>"#);
        let _ = writeln!(xml, r#"  </RectilinearGrid>"#);
        let _ = write!(xml, r#"  <AppendedData encoding="raw">"#);
        let mut out = xml.into_bytes();
        out.push(b'_');
        out.extend_from_slice(&appended);
        out.extend_from_slice(b"\n  </AppendedData>\n</VTKFile>\n");
        out
    }
}

/// A surface result's mesh: triangles in 3D, segments in 2D.
pub struct VtkSurface<'a> {
    /// x, y, z of each vertex, m.
    pub vertices: &'a [f64],
    /// Vertex indices, `corners` per cell.
    pub cells: &'a [usize],
    /// 3 for triangles, 2 for segments.
    pub corners: usize,
}

impl VtkSurface<'_> {
    /// The `.vtp` file of `arrays`, one value (of `components`) per cell,
    /// in the result's order.
    pub fn write(
        &self,
        arrays: &[PointArray],
        vectors: Option<&str>,
        time: Option<f64>,
    ) -> Vec<u8> {
        let points = self.vertices.len() / 3;
        let count = self.cells.len() / self.corners.max(1);
        let mut xml = String::new();
        let mut appended: Vec<u8> = Vec::new();
        let mut entry = |xml: &mut String,
                         kind: &str,
                         name: &str,
                         components: usize,
                         bytes: &[u8]| {
            let _ = writeln!(
                xml,
                r#"      <DataArray type="{kind}" Name="{name}" NumberOfComponents="{components}" format="appended" offset="{}"/>"#,
                appended.len()
            );
            appended.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            appended.extend_from_slice(bytes);
        };
        let _ = writeln!(xml, r#"<?xml version="1.0"?>"#);
        let _ = writeln!(
            xml,
            r#"<VTKFile type="PolyData" version="1.0" byte_order="LittleEndian" header_type="UInt64">"#
        );
        let _ = writeln!(xml, r#"  <PolyData>"#);
        if let Some(time) = time {
            let _ = writeln!(xml, r#"    <FieldData>"#);
            let _ = writeln!(
                xml,
                r#"      <DataArray type="Float64" Name="TimeValue" NumberOfTuples="1" format="ascii">{time:e}</DataArray>"#
            );
            let _ = writeln!(xml, r#"    </FieldData>"#);
        }
        let (polys, lines) = match self.corners {
            2 => (0, count),
            _ => (count, 0),
        };
        let _ = writeln!(
            xml,
            r#"    <Piece NumberOfPoints="{points}" NumberOfVerts="0" NumberOfLines="{lines}" NumberOfStrips="0" NumberOfPolys="{polys}">"#
        );
        match vectors {
            Some(name) => {
                let _ = writeln!(xml, r#"    <CellData Vectors="{name}">"#);
            }
            None => {
                let _ = writeln!(xml, r#"    <CellData>"#);
            }
        }
        for array in arrays {
            match &array.values {
                PointValues::Float(values) => {
                    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
                    entry(&mut xml, "Float64", &array.name, array.components, &bytes);
                }
                PointValues::Int(values) => {
                    let bytes: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()).collect();
                    entry(&mut xml, "Int32", &array.name, 1, &bytes);
                }
            }
        }
        let _ = writeln!(xml, r#"    </CellData>"#);
        let _ = writeln!(xml, r#"    <Points>"#);
        let bytes: Vec<u8> = self.vertices.iter().flat_map(|v| v.to_le_bytes()).collect();
        entry(&mut xml, "Float64", "Points", 3, &bytes);
        let _ = writeln!(xml, r#"    </Points>"#);
        let tag = if self.corners == 2 { "Lines" } else { "Polys" };
        let _ = writeln!(xml, r#"    <{tag}>"#);
        let connectivity: Vec<u8> = self
            .cells
            .iter()
            .flat_map(|&i| (i as i64).to_le_bytes())
            .collect();
        entry(&mut xml, "Int64", "connectivity", 1, &connectivity);
        let offsets: Vec<u8> = (1..=count)
            .flat_map(|cell| ((cell * self.corners) as i64).to_le_bytes())
            .collect();
        entry(&mut xml, "Int64", "offsets", 1, &offsets);
        let _ = writeln!(xml, r#"    </{tag}>"#);
        let _ = writeln!(xml, r#"    </Piece>"#);
        let _ = writeln!(xml, r#"  </PolyData>"#);
        let _ = write!(xml, r#"  <AppendedData encoding="raw">"#);
        let mut out = xml.into_bytes();
        out.push(b'_');
        out.extend_from_slice(&appended);
        out.extend_from_slice(b"\n  </AppendedData>\n</VTKFile>\n");
        out
    }
}

/// Where a result's values are, as VTK writes them.
pub enum VtkMesh<'a> {
    /// A `.vtr`, values at the points.
    Grid(VtkGrid<'a>),
    /// A `.vtp`, values on the cells.
    Surface(VtkSurface<'a>),
}

impl VtkMesh<'_> {
    pub fn write(
        &self,
        arrays: &[PointArray],
        vectors: Option<&str>,
        time: Option<f64>,
    ) -> Vec<u8> {
        match self {
            VtkMesh::Grid(grid) => grid.write(arrays, vectors, time),
            VtkMesh::Surface(surface) => surface.write(arrays, vectors, time),
        }
    }

    /// The file extension, without its dot.
    pub fn extension(&self) -> &'static str {
        match self {
            VtkMesh::Grid(_) => "vtr",
            VtkMesh::Surface(_) => "vtp",
        }
    }
}

/// Values of x-outer, z-inner order in VTK's, x fastest.
fn reorder<T: Copy, const N: usize>(
    values: &[T],
    components: usize,
    [nx, ny, nz]: [usize; 3],
    bytes: fn(T) -> [u8; N],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * N);
    for k in 0..nz {
        for j in 0..ny {
            for i in 0..nx {
                let point = (i * ny + j) * nz + k;
                for c in 0..components {
                    out.extend_from_slice(&bytes(values[point * components + c]));
                }
            }
        }
    }
    out
}

/// A `.pvd` collection of `files`, each at its time, s.
pub fn collection(files: &[(f64, String)]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\"?>\n<VTKFile type=\"Collection\" version=\"1.0\">\n  <Collection>\n",
    );
    for (time, file) in files {
        let _ = writeln!(
            xml,
            r#"    <DataSet timestep="{time:e}" part="0" file="{file}"/>"#
        );
    }
    xml.push_str("  </Collection>\n</VTKFile>\n");
    xml
}

/// Files stored uncompressed in a zip archive. Fails past 4 GiB, which
/// would need ZIP64.
pub fn zip(files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, &'static str> {
    let too_big = "the archive would pass 4 GiB; export fewer frames";
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let offset = u32::try_from(out.len()).map_err(|_| too_big)?;
        let size = u32::try_from(data.len()).map_err(|_| too_big)?;
        let crc = crc32(data);
        let name = name.as_bytes();
        let header = |signature: u32, central: bool| {
            let mut h = Vec::new();
            h.extend_from_slice(&signature.to_le_bytes());
            if central {
                h.extend_from_slice(&20u16.to_le_bytes()); // made by
            }
            h.extend_from_slice(&20u16.to_le_bytes()); // needed
            h.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
            h.extend_from_slice(&0u16.to_le_bytes()); // stored
            h.extend_from_slice(&0u32.to_le_bytes()); // time and date
            h.extend_from_slice(&crc.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&size.to_le_bytes());
            h.extend_from_slice(&(name.len() as u16).to_le_bytes());
            h.extend_from_slice(&0u16.to_le_bytes()); // extra
            if central {
                h.extend_from_slice(&[0; 6]); // comment, disk, internal attributes
                h.extend_from_slice(&0u32.to_le_bytes()); // external attributes
                h.extend_from_slice(&offset.to_le_bytes());
            }
            h.extend_from_slice(name);
            h
        };
        out.extend(header(0x0403_4b50, false));
        out.extend_from_slice(data);
        central.extend(header(0x0201_4b50, true));
    }
    let start = u32::try_from(out.len()).map_err(|_| too_big)?;
    let length = u32::try_from(central.len()).map_err(|_| too_big)?;
    let count = u16::try_from(files.len()).map_err(|_| "too many files for a zip")?;
    out.extend(central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // disks
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment
    Ok(out)
}

fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|n| {
            (0..8).fold(n as u32, |c, _| {
                if c & 1 == 1 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                }
            })
        })
    });
    !data.iter().fold(!0u32, |c, &b| {
        table[((c ^ u32::from(b)) & 0xff) as usize] ^ (c >> 8)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn points_go_x_fastest() {
        // Two points along x, three along z: values numbered x outer.
        let values: Vec<f64> = (0..6).map(f64::from).collect();
        let bytes = reorder(&values, 1, [2, 1, 3], f64::to_le_bytes);
        let back: Vec<f64> = bytes
            .chunks(8)
            .map(|b| f64::from_le_bytes(b.try_into().unwrap()))
            .collect();
        assert_eq!(back, [0.0, 3.0, 1.0, 4.0, 2.0, 5.0]);
    }

    #[test]
    fn a_grid_file_has_its_arrays_and_offsets() {
        let axes = [&[0.0, 1.0][..], &[0.0][..], &[0.0, 0.5, 1.0][..]];
        let grid = VtkGrid { axes };
        let file = grid.write(
            &[PointArray {
                name: "E_re".to_owned(),
                components: 3,
                values: PointValues::Float(vec![1.0; 18]),
            }],
            Some("E_re"),
            None,
        );
        let text = String::from_utf8_lossy(&file);
        assert!(text.contains(r#"WholeExtent="0 1 0 0 0 2""#));
        assert!(
            text.contains(r#"Name="E_re" NumberOfComponents="3" format="appended" offset="0""#)
        );
        // 8 bytes of size and 18 values before x.
        assert!(text.contains(r#"Name="x" NumberOfComponents="1" format="appended" offset="152""#));
    }

    #[test]
    fn a_surface_file_has_its_triangles_and_cell_values() {
        let vertices = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0];
        let cells = [0, 1, 2, 1, 3, 2];
        let surface = VtkSurface {
            vertices: &vertices,
            cells: &cells,
            corners: 3,
        };
        let file = surface.write(
            &[PointArray {
                name: "J_s_re".to_owned(),
                components: 3,
                values: PointValues::Float(vec![1.0; 6]),
            }],
            Some("J_s_re"),
            None,
        );
        let text = String::from_utf8_lossy(&file);
        assert!(text.contains(r#"<Piece NumberOfPoints="4" NumberOfVerts="0" NumberOfLines="0" NumberOfStrips="0" NumberOfPolys="2">"#), "{text}");
        assert!(text.contains(r#"<CellData Vectors="J_s_re">"#), "{text}");
        assert!(text.contains(r#"Name="connectivity""#) && text.contains(r#"Name="offsets""#));
    }

    #[test]
    fn a_zip_lists_its_files() {
        let zip = zip(&[("a.txt".to_owned(), b"hello".to_vec())]).unwrap();
        assert_eq!(&zip[..4], &0x0403_4b50u32.to_le_bytes());
        let end = zip.len() - 22;
        assert_eq!(&zip[end..end + 4], &0x0605_4b50u32.to_le_bytes());
        assert_eq!(u16::from_le_bytes([zip[end + 10], zip[end + 11]]), 1);
        // The central directory starts where the end record says, with its
        // signature, and its entry is 46 bytes and the name.
        let at = |i: usize| u32::from_le_bytes(zip[i..i + 4].try_into().unwrap()) as usize;
        let (length, start) = (at(end + 12), at(end + 16));
        assert_eq!(at(start), 0x0201_4b50);
        assert_eq!(length, 46 + "a.txt".len());
        assert_eq!(start + length, end);
    }
}
