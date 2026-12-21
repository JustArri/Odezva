//! Results: what each output asked for, in SI units, whatever solver
//! produced it.
//!
//! Result types are generic over the array type `A`: [`Array`] holds the
//! data, [`ArrayRef`] names a stored dataset (see the job service's store).

use super::packed::{Encoding, Packed};
use crate::data::{
    domain::Face,
    element::ElementId,
    excitation::{ExcitationCopy, Terminal},
    material::MaterialId,
    output::OutputId,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A complex number; arrays of them are stored as `complex128`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Complex {
    pub re: f64,
    pub im: f64,
}

impl Complex {
    pub const ZERO: Complex = Complex { re: 0.0, im: 0.0 };

    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    /// `e^{jφ}`.
    pub fn cis(phase: f64) -> Self {
        Self::new(phase.cos(), phase.sin())
    }

    pub fn conj(self) -> Self {
        Self::new(self.re, -self.im)
    }

    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }

    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }

    /// `e^z`.
    pub fn exp(self) -> Self {
        Self::cis(self.im) * self.re.exp()
    }
}

impl std::ops::Add for Complex {
    type Output = Complex;

    fn add(self, other: Complex) -> Complex {
        Complex::new(self.re + other.re, self.im + other.im)
    }
}

impl std::ops::AddAssign for Complex {
    fn add_assign(&mut self, other: Complex) {
        *self = *self + other;
    }
}

impl std::ops::Sub for Complex {
    type Output = Complex;

    fn sub(self, other: Complex) -> Complex {
        Complex::new(self.re - other.re, self.im - other.im)
    }
}

impl std::ops::Mul for Complex {
    type Output = Complex;

    fn mul(self, other: Complex) -> Complex {
        Complex::new(
            self.re * other.re - self.im * other.im,
            self.re * other.im + self.im * other.re,
        )
    }
}

impl std::ops::Mul<f64> for Complex {
    type Output = Complex;

    fn mul(self, factor: f64) -> Complex {
        Complex::new(self.re * factor, self.im * factor)
    }
}

impl std::ops::Div for Complex {
    type Output = Complex;

    fn div(self, other: Complex) -> Complex {
        let norm = other.re * other.re + other.im * other.im;
        Complex::new(
            (self.re * other.re + self.im * other.im) / norm,
            (self.im * other.re - self.re * other.im) / norm,
        )
    }
}

/// The values of an array, in row-major order. Packed values serialize
/// plain, with their `encoding` and `frame` (values per frame) beside them.
#[derive(Debug, Clone, PartialEq)]
pub enum ArrayData {
    Real(Vec<f64>),
    Complex(Vec<Complex>),
    /// Frames packed as a monitor recorded them: see [`super::packed`].
    Packed(Packed),
}

/// [`ArrayData`] as JSON.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[cfg_attr(feature = "openapi", schema(as = ArrayData))]
#[derive(Serialize, Deserialize)]
#[serde(tag = "dtype", content = "values", rename_all = "snake_case")]
enum PlainData {
    Real(Vec<f64>),
    Complex(Vec<Complex>),
}

impl Serialize for ArrayData {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let unpacked;
        let (plain, packed) = match self {
            ArrayData::Packed(packed) => {
                unpacked = packed.unpack();
                (&unpacked, Some(packed))
            }
            plain => (plain, None),
        };
        let mut map = serializer.serialize_map(None)?;
        match plain {
            ArrayData::Real(values) => {
                map.serialize_entry("dtype", &Dtype::Real)?;
                map.serialize_entry("values", values)?;
            }
            ArrayData::Complex(values) => {
                map.serialize_entry("dtype", &Dtype::Complex)?;
                map.serialize_entry("values", values)?;
            }
            ArrayData::Packed(_) => unreachable!("unpacked above"),
        }
        // So a receiver packs the values as the sender had them.
        if let Some(packed) = packed {
            map.serialize_entry("encoding", &packed.encoding)?;
            map.serialize_entry("frame", &packed.frame)?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for ArrayData {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            #[serde(flatten)]
            data: PlainData,
            #[serde(default)]
            encoding: Option<Encoding>,
            #[serde(default)]
            frame: Option<usize>,
        }
        let wire = Wire::deserialize(deserializer)?;
        let data = match wire.data {
            PlainData::Real(values) => ArrayData::Real(values),
            PlainData::Complex(values) => ArrayData::Complex(values),
        };
        Ok(match wire.encoding {
            Some(encoding) => {
                let frame = wire.frame.unwrap_or(data.len());
                if frame == 0 || !data.len().is_multiple_of(frame) {
                    return Err(serde::de::Error::custom(
                        "a packed array's frame does not divide its values",
                    ));
                }
                ArrayData::Packed(Packed::of(&data, encoding, frame))
            }
            None => data,
        })
    }
}

#[cfg(feature = "openapi")]
impl utoipa::PartialSchema for ArrayData {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        <PlainData as utoipa::PartialSchema>::schema()
    }
}

#[cfg(feature = "openapi")]
impl utoipa::ToSchema for ArrayData {
    fn name() -> std::borrow::Cow<'static, str> {
        <PlainData as utoipa::ToSchema>::name()
    }

    fn schemas(
        schemas: &mut Vec<(
            String,
            utoipa::openapi::RefOr<utoipa::openapi::schema::Schema>,
        )>,
    ) {
        <PlainData as utoipa::ToSchema>::schemas(schemas)
    }
}

impl ArrayData {
    pub fn len(&self) -> usize {
        match self {
            ArrayData::Real(values) => values.len(),
            ArrayData::Complex(values) => values.len(),
            ArrayData::Packed(packed) => packed.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn dtype(&self) -> Dtype {
        match self {
            ArrayData::Real(_) => Dtype::Real,
            ArrayData::Complex(_) => Dtype::Complex,
            ArrayData::Packed(packed) => packed.dtype,
        }
    }

    /// Real values, borrowed or unpacked; `None` for complex ones.
    pub fn real_values(&self) -> Option<std::borrow::Cow<'_, [f64]>> {
        match self {
            ArrayData::Real(values) => Some(values.into()),
            ArrayData::Complex(_) => None,
            ArrayData::Packed(packed) => match packed.unpack() {
                ArrayData::Real(values) => Some(values.into()),
                _ => None,
            },
        }
    }

    /// Complex values, borrowed or unpacked; `None` for real ones.
    pub fn complex_values(&self) -> Option<std::borrow::Cow<'_, [Complex]>> {
        match self {
            ArrayData::Complex(values) => Some(values.into()),
            ArrayData::Real(_) => None,
            ArrayData::Packed(packed) => match packed.unpack() {
                ArrayData::Complex(values) => Some(values.into()),
                _ => None,
            },
        }
    }

    /// The values unpacked, if packed.
    pub fn plain(self) -> ArrayData {
        match self {
            ArrayData::Packed(packed) => packed.unpack(),
            plain => plain,
        }
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Dtype {
    /// `float64`.
    Real,
    /// `complex128`.
    Complex,
}

/// An n-dimensional array with its SI unit.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Array {
    pub shape: Vec<usize>,
    /// The SI unit: "s", "m", "Hz", "V/m", … or "" for numbers.
    pub unit: String,
    #[serde(flatten)]
    pub data: ArrayData,
}

impl Array {
    /// # Panics
    ///
    /// When `shape` does not match the number of values.
    pub fn new(shape: Vec<usize>, unit: &str, data: ArrayData) -> Self {
        assert_eq!(
            shape.iter().product::<usize>(),
            data.len(),
            "array shape does not match its data"
        );
        Self {
            shape,
            unit: unit.to_owned(),
            data,
        }
    }

    /// A one-dimensional real array.
    pub fn real(unit: &str, values: Vec<f64>) -> Self {
        Self::new(vec![values.len()], unit, ArrayData::Real(values))
    }

    /// A one-dimensional complex array.
    pub fn complex(unit: &str, values: Vec<Complex>) -> Self {
        Self::new(vec![values.len()], unit, ArrayData::Complex(values))
    }
}

/// A stored array: its shape, unit and type, and the dataset to fetch it by.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArrayRef {
    /// Unique within its output or diagnostic; the file is `<dataset>.npy`,
    /// or `<dataset>.odz` when packed.
    pub dataset: String,
    pub shape: Vec<usize>,
    pub unit: String,
    pub dtype: Dtype,
    /// How the array is packed; absent: plain `.npy` in f64. Served as
    /// f64 `.npy` either way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<Encoding>,
    /// Where the array is kept when not with the job that lists it: in a
    /// split job, a large array of a part. Served from there all the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<Location>,
}

/// Where an array of a split job's part is kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// The part; its dataset has the same name there.
    pub job: super::JobId,
    /// The job service that has the part, if not this one. Its arrays are
    /// fetched from there when first read, and kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// The dataset's name at the part, where it differs: a sweep's points
    /// share names, which the sweep job prefixes with `p<point>.`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dataset: Option<String>,
}

impl ArrayRef {
    /// The array's file name.
    pub fn file_name(&self) -> String {
        let extension = if self.encoding.is_some() {
            "odz"
        } else {
            "npy"
        };
        format!("{}.{extension}", self.dataset)
    }
}

/// A real signal sampled evenly in time.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeSignal<A> {
    /// The time of the first sample, s.
    pub start: f64,
    /// The time between samples, s.
    pub step: f64,
    /// `[samples]`, real.
    pub values: A,
    /// The spectrum, divided by the excitation signal's: the steady-state
    /// phasor for the signal replaced by `cos(2πft)`, amplitude kept. Time-
    /// domain solvers give it over the setup's frequency points; datasets
    /// `frequencies` and `spectrum`.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub spectrum: Option<Spectrum<A>>,
    /// The absolute spectrum over the output's band, the plain Fourier
    /// transform of `values` (V·s/m for E); datasets `band_frequencies` and
    /// `band_spectrum`.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub band: Option<Spectrum<A>>,
    /// The conversion functions, `[orders, frequencies]`: Hₙ(f) =
    /// Y(f + n·f_m) / X(f).
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub conversion: Option<ConversionData<A>>,
}

/// What a periodically modulated run gives at each order: input at f
/// leaving at f + n·`modulation_frequency`. Datasets `conversion_orders`,
/// `conversion_frequencies` and `conversion`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConversionData<A> {
    /// Hz.
    pub modulation_frequency: f64,
    /// `[orders]`, real: the orders n, ascending.
    pub orders: A,
    /// `[frequencies]`, Hz: the input frequencies f.
    pub frequencies: A,
    /// Complex: `[orders, frequencies]` for a probe, `[orders, frequencies,
    /// terminals, terminals]` for S-parameters, referred to each port's own
    /// wave impedance.
    pub values: A,
}

impl<A> ConversionData<A> {
    fn arrays(&self) -> [(&'static str, &A); 3] {
        [
            ("conversion_orders", &self.orders),
            ("conversion_frequencies", &self.frequencies),
            ("conversion", &self.values),
        ]
    }

    fn map<B, E>(
        self,
        f: &mut impl FnMut(&'static str, A) -> Result<B, E>,
    ) -> Result<ConversionData<B>, E> {
        Ok(ConversionData {
            modulation_frequency: self.modulation_frequency,
            orders: f("conversion_orders", self.orders)?,
            frequencies: f("conversion_frequencies", self.frequencies)?,
            values: f("conversion", self.values)?,
        })
    }
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `A`.
fn none<T>() -> Option<T> {
    None
}

/// Complex values at frequencies.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spectrum<A> {
    /// `[frequencies]`, Hz.
    pub frequencies: A,
    /// `[frequencies]`, complex.
    pub values: A,
}

/// Where a field result's values are: every component is given on it.
/// Arrays index the axes in x, y, z order, skipping those the project does
/// not have, so a 1D grid's shape is `[nz]` and a 3D one's `[nx, ny, nz]`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Grid<A> {
    /// Coordinates along each axis, m; the values are at every combination.
    /// Datasets `grid.x`, `grid.y`, `grid.z`.
    Rectilinear {
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        x: Option<A>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        y: Option<A>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        z: Option<A>,
        /// The material each point's values belong to, by id, real, of
        /// the grid's shape; from solvers that tell. A point on a
        /// conductor's surface belongs to the side outside it. Dataset
        /// `grid.materials`.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        materials: Option<A>,
    },
    /// Scattered points, for solvers without a structured mesh:
    /// `[points, axes]`, m; shape `[points]`. Dataset `grid.positions`.
    Points { positions: A },
    /// Conductors' surfaces as a mesh, the values one per cell: triangles
    /// in 3D, segments of the outlines in 2D (per unit length along y).
    /// Shape `[cells]`.
    Surface {
        /// `[vertices, 3]`, m. Dataset `grid.vertices`.
        vertices: A,
        /// `[cells, 3]` (or `[cells, 2]` in 2D), indices into `vertices`,
        /// real. Dataset `grid.cells`.
        cells: A,
        /// `[cells, 3]`, unit, out of the conductor. Dataset
        /// `grid.normals`.
        normals: A,
        /// `[cells]`, m² (m in 2D). Dataset `grid.areas`.
        areas: A,
        /// `[cells]`, the conductor's material id, real. Dataset
        /// `grid.materials`.
        materials: A,
    },
}

impl<A> Grid<A> {
    /// A grid along z, as 1D solvers give.
    pub fn z(z: A) -> Self {
        Grid::Rectilinear {
            x: None,
            y: None,
            z: Some(z),
            materials: None,
        }
    }

    fn arrays(&self) -> Vec<(&'static str, &A)> {
        match self {
            Grid::Rectilinear { x, y, z, materials } => [
                ("grid.x", x),
                ("grid.y", y),
                ("grid.z", z),
                ("grid.materials", materials),
            ]
            .into_iter()
            .filter_map(|(name, array)| Some((name, array.as_ref()?)))
            .collect(),
            Grid::Points { positions } => vec![("grid.positions", positions)],
            Grid::Surface {
                vertices,
                cells,
                normals,
                areas,
                materials,
            } => vec![
                ("grid.vertices", vertices),
                ("grid.cells", cells),
                ("grid.normals", normals),
                ("grid.areas", areas),
                ("grid.materials", materials),
            ],
        }
    }

    fn map<B, E>(self, f: &mut impl FnMut(&'static str, A) -> Result<B, E>) -> Result<Grid<B>, E> {
        Ok(match self {
            Grid::Rectilinear { x, y, z, materials } => Grid::Rectilinear {
                x: x.map(|array| f("grid.x", array)).transpose()?,
                y: y.map(|array| f("grid.y", array)).transpose()?,
                z: z.map(|array| f("grid.z", array)).transpose()?,
                materials: materials
                    .map(|array| f("grid.materials", array))
                    .transpose()?,
            },
            Grid::Points { positions } => Grid::Points {
                positions: f("grid.positions", positions)?,
            },
            Grid::Surface {
                vertices,
                cells,
                normals,
                areas,
                materials,
            } => Grid::Surface {
                vertices: f("grid.vertices", vertices)?,
                cells: f("grid.cells", cells)?,
                normals: f("grid.normals", normals)?,
                areas: f("grid.areas", areas)?,
                materials: f("grid.materials", materials)?,
            },
        })
    }
}

/// The phasor of a field at one frequency.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldSnapshot<A> {
    /// Hz.
    pub frequency: f64,
    pub grid: Grid<A>,
    /// The grid's shape, complex.
    pub x: A,
    /// The grid's shape, complex.
    pub y: A,
    /// The grid's shape, complex. In 1D only the power flow has one.
    pub z: A,
}

/// A field at sampled times.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldSeries<A> {
    /// `[times]`, s.
    pub times: A,
    pub grid: Grid<A>,
    /// `[times, …the grid's shape]`, real.
    pub x: A,
    /// `[times, …the grid's shape]`, real.
    pub y: A,
    /// `[times, …the grid's shape]`, real.
    pub z: A,
}

/// A scalar quantity at one frequency: an energy density averaged over a
/// period (real), or the phasor of a linear one, such as surface charge
/// (complex).
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScalarSnapshot<A> {
    /// Hz.
    pub frequency: f64,
    pub grid: Grid<A>,
    /// The grid's shape: real for an average, complex for a phasor.
    pub values: A,
}

/// A scalar quantity at sampled times.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScalarSeries<A> {
    /// `[times]`, s.
    pub times: A,
    pub grid: Grid<A>,
    /// `[times, …the grid's shape]`, real.
    pub values: A,
}

/// The S-matrix over the project's frequencies of interest.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SMatrix<A> {
    /// The port modes, in matrix order.
    pub terminals: Vec<Terminal>,
    /// Ω, one per terminal: its port's.
    pub reference_impedances: Vec<f64>,
    /// `[frequencies]`, Hz.
    pub frequencies: A,
    /// `[frequencies, terminals, terminals]`, complex: `values[f][i][j]` is
    /// S_ij, terminal `j` excited.
    pub values: A,
    /// The conversion matrix, `[orders, frequencies, terminals, terminals]`:
    /// Sᵢⱼ,ₙ(f) = bᵢ(f + n·f_m) / aⱼ(f).
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub conversion: Option<ConversionData<A>>,
    /// Ω, one per terminal: its port's own wave impedance, which the
    /// conversion is referred to and combining needs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wave_impedances: Vec<f64>,
    /// rad, `[frequency, terminal]`: the phase a wave gains on its way
    /// from its port to its reference plane, negative for a plane inside.
    /// The values and the conversion are referred to those planes. Absent
    /// means 0.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub reference_phases: Option<A>,
    /// Hz, one per terminal: below it its mode carries no power and its
    /// S-parameters are 0. Absent means none cut off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cutoff_frequencies: Vec<f64>,
    /// Ω, `[frequency, terminal]`: each waveguide port mode's line
    /// impedance from its voltage path or current loop, NaN where it has
    /// none or it is unknown. Absent when no mode has one.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub line_impedances: Option<A>,
    /// Ω, `[frequency, terminal]`: the reference impedances at each
    /// frequency, present when one follows its line's impedance;
    /// `reference_impedances` then gives that one at the mode frequency.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub reference_impedance_spectrum: Option<A>,
    /// Ω, complex, `[frequency, terminal]`: each discrete port's load's
    /// impedance, NaN for a port without one. The values stay referred to
    /// the reference impedances; views and goals refer S to the loads as
    /// power waves. Absent when no port has a load.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub load_impedances: Option<A>,
    /// In a part of a split job, the columns it ran, by terminal index.
    /// Its other columns are NaN, and its values are not referred to the
    /// reference impedances, which takes every column: they stay power
    /// waves against each port's own impedance ([`Self::own_at`]) until
    /// the parts are joined. Absent: every column, referred.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub driven: Vec<usize>,
}

impl SMatrix<Array> {
    /// The reference impedances at frequency `k`, Ω.
    pub fn references_at(&self, k: usize) -> Vec<f64> {
        let n = self.terminals.len();
        match self.reference_impedance_spectrum.as_ref().map(|a| &a.data) {
            Some(ArrayData::Real(values)) => values[k * n..(k + 1) * n].to_vec(),
            _ => self.reference_impedances.clone(),
        }
    }

    /// The impedances the ports' own waves are power waves against at
    /// frequency `k`, Ω: a mode's line impedance where it has one, else
    /// its wave impedance. Where its line impedance is unknown, the
    /// reference itself: there S stayed referred to the mode.
    pub fn own_at(&self, k: usize) -> Vec<f64> {
        let n = self.terminals.len();
        let references = self.references_at(k);
        let lines = match self.line_impedances.as_ref().map(|a| &a.data) {
            Some(ArrayData::Real(values)) => Some(values),
            _ => None,
        };
        (0..n)
            .map(|i| {
                let has_line = lines.is_some_and(|values| {
                    (0..values.len() / n.max(1)).any(|k| values[k * n + i].is_finite())
                });
                match lines {
                    Some(values) if has_line => {
                        let z = values[k * n + i];
                        if z.is_finite() { z } else { references[i] }
                    }
                    _ => self
                        .wave_impedances
                        .get(i)
                        .copied()
                        .unwrap_or(references[i]),
                }
            })
            .collect()
    }
}

/// The port waves of a run that drives several terminals together, for an
/// S-parameter output: each listed port mode's incident and outgoing waves
/// divided by the reference signal's spectrum (F-parameters), and each
/// driven one's active S-parameter, Sᵢ = bᵢ / aᵢ = Σⱼ Sᵢⱼ aⱼ / aᵢ in a
/// linear structure. Waves are power waves referred to each port's
/// reference impedance.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveSParameters<A> {
    /// The listed port modes, in the order of the F-parameters' columns.
    pub terminals: Vec<Terminal>,
    /// Ω, one per terminal: its port's.
    pub reference_impedances: Vec<f64>,
    /// `[frequencies]`, Hz.
    pub frequencies: A,
    /// `[frequencies, terminals]`, complex, √(W/m²) in 1D: the incident
    /// F-parameters, aᵢ over the reference signal.
    pub incident: A,
    /// `[frequencies, terminals]`, complex, √(W/m²) in 1D: the outgoing
    /// (reflected) F-parameters, bᵢ over the reference signal.
    pub outgoing: A,
    /// The indices into `terminals` of the port modes the run drives, in
    /// the order of the active columns.
    pub driven: Vec<usize>,
    /// `[frequencies, driven]`, complex: the active S-parameters.
    pub values: A,
    /// `[frequencies, driven]`, complex, Ω: the impedance each driven port
    /// sees, Z_ref (1 + Sᵢ) / (1 − Sᵢ).
    pub impedances: A,
}

/// Port modes' power waves as they are, for runs whose spectra are not
/// transfer functions: over time, and their Fourier transforms. Waves are
/// referred to each port's reference impedance, at its port.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortSignals<A> {
    /// The listed port modes.
    pub terminals: Vec<Terminal>,
    /// Ω, one per terminal.
    pub reference_impedances: Vec<f64>,
    /// s: the first sample's time and the time between samples.
    pub start: f64,
    pub step: f64,
    /// `[times, terminals]`, real: aᵢ(t), √(W/m²) in 1D.
    pub incident: A,
    /// `[times, terminals]`, real: bᵢ(t).
    pub outgoing: A,
    /// `[frequencies]`, Hz: the band.
    pub frequencies: A,
    /// `[frequencies, terminals]`, complex: Aᵢ(f) = Σ aᵢ(t) e^{−j2πft} Δt,
    /// √(W/m²)·s in 1D.
    pub incident_spectrum: A,
    /// `[frequencies, terminals]`, complex: Bᵢ(f).
    pub outgoing_spectrum: A,
    /// `[frequencies, terminals]`, real: the energy spectral density
    /// 2|Aᵢ(f)|², J/(m²·Hz) in 1D, so ∫₀^∞ of it is ∫aᵢ(t)² dt, the energy
    /// the wave carried. Over the band only; absent in results saved before
    /// it existed.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub incident_energy: Option<A>,
    /// `[frequencies, terminals]`, real: 2|Bᵢ(f)|².
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub outgoing_energy: Option<A>,
    /// `[times, terminals]`, Ω (per square in 1D): the TDR impedance
    /// profile Zᵢ(t) = Rᵢ (Aᵢ + Bᵢ)/(Aᵢ − Bᵢ), Aᵢ(t) and Bᵢ(t) the running
    /// integrals of aᵢ and bᵢ; see [`tdr_impedance`]. Present when a listed
    /// port mode is driven with DC content; NaN for the others.
    ///
    /// [`tdr_impedance`]: crate::jobs::network::tdr_impedance
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub tdr_impedance: Option<A>,
}

/// Where one run's power goes, per frequency: the steady state for the
/// signal replaced by `cos(2πft)`, as spectra are. Powers are per unit area
/// in 1D, W/m².
///
/// `incident = Σ ports + Σ faces + Σ materials + Σ elements + residual`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnergyBalance<A> {
    /// `[frequencies]`, Hz.
    pub frequencies: A,
    /// `[frequencies]`: the power the run's excitation brings in.
    pub incident: A,
    /// The port modes, in the order of `ports`' rows.
    pub port_terminals: Vec<Terminal>,
    /// `[ports, frequencies]`: the power each port mode takes away.
    pub ports: A,
    /// The open faces without a port, in the order of `faces`' rows.
    pub face_names: Vec<Face>,
    /// `[faces, frequencies]`: the power radiated out through each.
    pub faces: A,
    /// The lossy materials, in the order of `materials`' rows.
    pub material_ids: Vec<BalanceMaterial>,
    /// `[materials, frequencies]`: the power each absorbs. Negative where a
    /// time-varying material gives energy to the field.
    pub materials: A,
    /// The lumped elements, in the order of `elements`' rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub element_ids: Vec<BalanceElement>,
    /// `[elements, frequencies]`: the power each absorbs, ½ Re(E J*);
    /// negative where a time-varying element gives energy to the field.
    /// Only in runs with elements.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub elements: Option<A>,
    /// The ports whose stretch of the faces is measured by its flux, in
    /// the order of `other_modes`' rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_mode_ports: Vec<ExcitationCopy>,
    /// `[ports, frequencies]`: the power each port takes away in modes it
    /// does not list, or as radiation that is not guided. Only where ports
    /// are measured by their flux (2D).
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub other_modes: Option<A>,
    /// `[frequencies]`: the scattered field's power out of the domain. Only
    /// in runs a plane wave drives through a total-field box (2D).
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub scattered: Option<A>,
    /// `[frequencies]`, W/m²: the plane wave's intensity, so that a power
    /// over it is a cross section. Only with `scattered`.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub intensity: Option<A>,
    /// `[frequencies]`: what the other terms do not account for; small in
    /// a converged run of time-invariant materials.
    pub residual: A,
    /// `[frequencies]`: radiated / accepted, where the excited port mode
    /// accepts what it brings in less what comes back to it, and radiated
    /// is what leaves through open faces without a port. Only in runs a
    /// port drives; 0 where the port accepts almost nothing.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub radiation_efficiency: Option<A>,
    /// `[frequencies]`: radiated / incident. Only in runs a port drives.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub total_efficiency: Option<A>,
    /// The energies of a time-domain run, summed over the whole run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub totals: Option<EnergyTotals>,
}

/// A material of an energy balance.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceMaterial {
    pub id: MaterialId,
    pub name: String,
}

/// A lumped element of an energy balance.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceElement {
    pub id: ElementId,
    pub name: String,
}

/// The energies of a time-domain run, J/m² in 1D:
/// `injected + modulation = ports + radiated + absorbed + stored +
/// residual`. Unlike the spectra, they hold for time-varying materials and
/// elements too. Lumped elements count in `absorbed` (their resistances),
/// `stored` (their inductances and capacitances) and `modulation`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EnergyTotals {
    /// The SI unit of every total.
    pub unit: String,
    pub injected: f64,
    pub ports: f64,
    pub radiated: f64,
    pub absorbed: f64,
    /// Still in the domain when the run stopped.
    pub stored: f64,
    /// What time-varying materials and elements gave the field; negative
    /// when they took energy from it. `injected + modulation = ports + radiated + absorbed
    /// + stored + residual`.
    #[serde(default)]
    pub modulation: f64,
    pub residual: f64,
    /// Radiated / accepted over the run, where the port accepts what it
    /// brought in less what came back to it, plus the modulation. Only in
    /// runs a port drives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radiation_efficiency: Option<f64>,
    /// Radiated / injected over the run. Only in runs a port drives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_efficiency: Option<f64>,
}

/// A far-field pattern at one frequency, per unit of the run's reference
/// signal: the field r E (√ρ E in 2D) without its e^{−jkr}, over
/// directions (θ, φ). Through walls the transform takes images; directions
/// behind a wall have no field.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FarField<A> {
    /// Hz.
    pub frequency: f64,
    /// `[theta]`, rad: 0 to π, both ends, in 3D; 0 to 2π, without the
    /// end, in the x–z plane in 2D (from z towards x).
    pub theta: A,
    /// `[phi]`, rad: 0 to 2π, without the end; `[0]` in 2D.
    pub phi: A,
    /// `[theta, phi]`, complex: V in 3D, V/√m in 2D.
    pub e_theta: A,
    /// `[theta, phi]`, complex.
    pub e_phi: A,
    /// `[theta, phi]`, real: 4πU/P (2πU/P per unit length in 2D), U the
    /// radiation intensity and P the power the pattern carries.
    pub directivity: A,
    /// The power the pattern carries, W (W/m in 2D).
    pub radiated_power: f64,
    /// Where ports or sources drive the run: what they deliver to the
    /// structure, W (W/m in 2D), and the gain 4πU over it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_power: Option<f64>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub gain: Option<A>,
    /// Where ports drive the run: what they bring in, W (W/m in 2D), and
    /// the realized gain 4πU over it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stimulated_power: Option<f64>,
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub realized_gain: Option<A>,
    /// Where a plane wave drives the run: the bistatic radar cross section
    /// 4π|r E|²/|E_i|², m², of the scattered field; in 2D the scattering
    /// width 2π|√ρ E|²/|E_i|², m.
    #[serde(default = "none", skip_serializing_if = "Option::is_none")]
    pub rcs: Option<A>,
}

/// The data of one output.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OutputData<A> {
    TimeSignal(TimeSignal<A>),
    PortSignals(PortSignals<A>),
    Spectrum(Spectrum<A>),
    FieldSnapshot(FieldSnapshot<A>),
    FieldSeries(FieldSeries<A>),
    ScalarSnapshot(ScalarSnapshot<A>),
    ScalarSeries(ScalarSeries<A>),
    SMatrix(SMatrix<A>),
    ActiveSParameters(ActiveSParameters<A>),
    EnergyBalance(EnergyBalance<A>),
    FarField(FarField<A>),
}

impl<A> OutputData<A> {
    /// Every array with its name, in a fixed order.
    pub fn arrays(&self) -> Vec<(&'static str, &A)> {
        match self {
            OutputData::TimeSignal(data) => {
                let mut arrays = vec![("values", &data.values)];
                if let Some(spectrum) = &data.spectrum {
                    arrays.push(("frequencies", &spectrum.frequencies));
                    arrays.push(("spectrum", &spectrum.values));
                }
                if let Some(band) = &data.band {
                    arrays.push(("band_frequencies", &band.frequencies));
                    arrays.push(("band_spectrum", &band.values));
                }
                if let Some(conversion) = &data.conversion {
                    arrays.extend(conversion.arrays());
                }
                arrays
            }
            OutputData::Spectrum(data) => {
                vec![("frequencies", &data.frequencies), ("values", &data.values)]
            }
            OutputData::FieldSnapshot(data) => {
                let mut arrays = data.grid.arrays();
                arrays.extend([("x", &data.x), ("y", &data.y), ("z", &data.z)]);
                arrays
            }
            OutputData::FieldSeries(data) => {
                let mut arrays = vec![("times", &data.times)];
                arrays.extend(data.grid.arrays());
                arrays.extend([("x", &data.x), ("y", &data.y), ("z", &data.z)]);
                arrays
            }
            OutputData::ScalarSnapshot(data) => {
                let mut arrays = data.grid.arrays();
                arrays.push(("values", &data.values));
                arrays
            }
            OutputData::ScalarSeries(data) => {
                let mut arrays = vec![("times", &data.times)];
                arrays.extend(data.grid.arrays());
                arrays.push(("values", &data.values));
                arrays
            }
            OutputData::SMatrix(data) => {
                let mut arrays = vec![("frequencies", &data.frequencies), ("values", &data.values)];
                if let Some(conversion) = &data.conversion {
                    arrays.extend(conversion.arrays());
                }
                arrays.extend(
                    data.reference_phases
                        .as_ref()
                        .map(|values| ("reference_phases", values)),
                );
                arrays.extend(
                    data.line_impedances
                        .as_ref()
                        .map(|values| ("line_impedances", values)),
                );
                arrays.extend(
                    data.reference_impedance_spectrum
                        .as_ref()
                        .map(|values| ("reference_impedance_spectrum", values)),
                );
                arrays.extend(
                    data.load_impedances
                        .as_ref()
                        .map(|values| ("load_impedances", values)),
                );
                arrays
            }
            OutputData::PortSignals(data) => vec![
                ("incident", &data.incident),
                ("outgoing", &data.outgoing),
                ("frequencies", &data.frequencies),
                ("incident_spectrum", &data.incident_spectrum),
                ("outgoing_spectrum", &data.outgoing_spectrum),
            ]
            .into_iter()
            .chain(
                data.incident_energy
                    .as_ref()
                    .map(|values| ("incident_energy", values)),
            )
            .chain(
                data.outgoing_energy
                    .as_ref()
                    .map(|values| ("outgoing_energy", values)),
            )
            .chain(
                data.tdr_impedance
                    .as_ref()
                    .map(|values| ("tdr_impedance", values)),
            )
            .collect(),
            OutputData::FarField(data) => [
                ("theta", &data.theta),
                ("phi", &data.phi),
                ("e_theta", &data.e_theta),
                ("e_phi", &data.e_phi),
                ("directivity", &data.directivity),
            ]
            .into_iter()
            .chain(data.gain.as_ref().map(|values| ("gain", values)))
            .chain(
                data.realized_gain
                    .as_ref()
                    .map(|values| ("realized_gain", values)),
            )
            .chain(data.rcs.as_ref().map(|values| ("rcs", values)))
            .collect(),
            OutputData::ActiveSParameters(data) => vec![
                ("frequencies", &data.frequencies),
                ("incident", &data.incident),
                ("outgoing", &data.outgoing),
                ("values", &data.values),
                ("impedances", &data.impedances),
            ],
            OutputData::EnergyBalance(data) => {
                let mut arrays = vec![
                    ("frequencies", &data.frequencies),
                    ("incident", &data.incident),
                    ("ports", &data.ports),
                    ("faces", &data.faces),
                    ("materials", &data.materials),
                ];
                arrays.extend(
                    data.elements
                        .as_ref()
                        .map(|elements| ("elements", elements)),
                );
                // In the order `map` takes them.
                for (name, values) in [
                    ("other_modes", &data.other_modes),
                    ("scattered", &data.scattered),
                    ("intensity", &data.intensity),
                ] {
                    arrays.extend(values.as_ref().map(|values| (name, values)));
                }
                arrays.push(("residual", &data.residual));
                arrays.extend(
                    data.radiation_efficiency
                        .as_ref()
                        .map(|values| ("radiation_efficiency", values)),
                );
                arrays.extend(
                    data.total_efficiency
                        .as_ref()
                        .map(|values| ("total_efficiency", values)),
                );
                arrays
            }
        }
    }

    /// The same data with each array replaced by `f(name, array)`, in the
    /// order of [`OutputData::arrays`].
    pub fn map<B, E>(
        self,
        mut f: impl FnMut(&'static str, A) -> Result<B, E>,
    ) -> Result<OutputData<B>, E> {
        Ok(match self {
            OutputData::TimeSignal(data) => OutputData::TimeSignal(TimeSignal {
                start: data.start,
                step: data.step,
                values: f("values", data.values)?,
                spectrum: match data.spectrum {
                    Some(spectrum) => Some(Spectrum {
                        frequencies: f("frequencies", spectrum.frequencies)?,
                        values: f("spectrum", spectrum.values)?,
                    }),
                    None => None,
                },
                band: match data.band {
                    Some(band) => Some(Spectrum {
                        frequencies: f("band_frequencies", band.frequencies)?,
                        values: f("band_spectrum", band.values)?,
                    }),
                    None => None,
                },
                conversion: data
                    .conversion
                    .map(|conversion| conversion.map(&mut f))
                    .transpose()?,
            }),
            OutputData::Spectrum(data) => OutputData::Spectrum(Spectrum {
                frequencies: f("frequencies", data.frequencies)?,
                values: f("values", data.values)?,
            }),
            OutputData::FieldSnapshot(data) => OutputData::FieldSnapshot(FieldSnapshot {
                frequency: data.frequency,
                grid: data.grid.map(&mut f)?,
                x: f("x", data.x)?,
                y: f("y", data.y)?,
                z: f("z", data.z)?,
            }),
            OutputData::FieldSeries(data) => OutputData::FieldSeries(FieldSeries {
                times: f("times", data.times)?,
                grid: data.grid.map(&mut f)?,
                x: f("x", data.x)?,
                y: f("y", data.y)?,
                z: f("z", data.z)?,
            }),
            OutputData::ScalarSnapshot(data) => OutputData::ScalarSnapshot(ScalarSnapshot {
                frequency: data.frequency,
                grid: data.grid.map(&mut f)?,
                values: f("values", data.values)?,
            }),
            OutputData::ScalarSeries(data) => OutputData::ScalarSeries(ScalarSeries {
                times: f("times", data.times)?,
                grid: data.grid.map(&mut f)?,
                values: f("values", data.values)?,
            }),
            OutputData::SMatrix(data) => OutputData::SMatrix(SMatrix {
                terminals: data.terminals,
                reference_impedances: data.reference_impedances,
                frequencies: f("frequencies", data.frequencies)?,
                values: f("values", data.values)?,
                conversion: data
                    .conversion
                    .map(|conversion| conversion.map(&mut f))
                    .transpose()?,
                wave_impedances: data.wave_impedances,
                reference_phases: data
                    .reference_phases
                    .map(|values| f("reference_phases", values))
                    .transpose()?,
                cutoff_frequencies: data.cutoff_frequencies,
                line_impedances: data
                    .line_impedances
                    .map(|values| f("line_impedances", values))
                    .transpose()?,
                reference_impedance_spectrum: data
                    .reference_impedance_spectrum
                    .map(|values| f("reference_impedance_spectrum", values))
                    .transpose()?,
                load_impedances: data
                    .load_impedances
                    .map(|values| f("load_impedances", values))
                    .transpose()?,
                driven: data.driven,
            }),
            OutputData::PortSignals(data) => OutputData::PortSignals(PortSignals {
                terminals: data.terminals,
                reference_impedances: data.reference_impedances,
                start: data.start,
                step: data.step,
                incident: f("incident", data.incident)?,
                outgoing: f("outgoing", data.outgoing)?,
                frequencies: f("frequencies", data.frequencies)?,
                incident_spectrum: f("incident_spectrum", data.incident_spectrum)?,
                outgoing_spectrum: f("outgoing_spectrum", data.outgoing_spectrum)?,
                incident_energy: data
                    .incident_energy
                    .map(|values| f("incident_energy", values))
                    .transpose()?,
                outgoing_energy: data
                    .outgoing_energy
                    .map(|values| f("outgoing_energy", values))
                    .transpose()?,
                tdr_impedance: data
                    .tdr_impedance
                    .map(|values| f("tdr_impedance", values))
                    .transpose()?,
            }),
            OutputData::FarField(data) => OutputData::FarField(FarField {
                frequency: data.frequency,
                theta: f("theta", data.theta)?,
                phi: f("phi", data.phi)?,
                e_theta: f("e_theta", data.e_theta)?,
                e_phi: f("e_phi", data.e_phi)?,
                directivity: f("directivity", data.directivity)?,
                radiated_power: data.radiated_power,
                accepted_power: data.accepted_power,
                gain: data.gain.map(|values| f("gain", values)).transpose()?,
                stimulated_power: data.stimulated_power,
                realized_gain: data
                    .realized_gain
                    .map(|values| f("realized_gain", values))
                    .transpose()?,
                rcs: data.rcs.map(|values| f("rcs", values)).transpose()?,
            }),
            OutputData::ActiveSParameters(data) => {
                OutputData::ActiveSParameters(ActiveSParameters {
                    terminals: data.terminals,
                    reference_impedances: data.reference_impedances,
                    frequencies: f("frequencies", data.frequencies)?,
                    incident: f("incident", data.incident)?,
                    outgoing: f("outgoing", data.outgoing)?,
                    driven: data.driven,
                    values: f("values", data.values)?,
                    impedances: f("impedances", data.impedances)?,
                })
            }
            OutputData::EnergyBalance(data) => OutputData::EnergyBalance(EnergyBalance {
                frequencies: f("frequencies", data.frequencies)?,
                incident: f("incident", data.incident)?,
                port_terminals: data.port_terminals,
                ports: f("ports", data.ports)?,
                face_names: data.face_names,
                faces: f("faces", data.faces)?,
                material_ids: data.material_ids,
                materials: f("materials", data.materials)?,
                element_ids: data.element_ids,
                elements: data
                    .elements
                    .map(|elements| f("elements", elements))
                    .transpose()?,
                other_mode_ports: data.other_mode_ports,
                other_modes: data
                    .other_modes
                    .map(|values| f("other_modes", values))
                    .transpose()?,
                scattered: data
                    .scattered
                    .map(|values| f("scattered", values))
                    .transpose()?,
                intensity: data
                    .intensity
                    .map(|values| f("intensity", values))
                    .transpose()?,
                residual: f("residual", data.residual)?,
                radiation_efficiency: data
                    .radiation_efficiency
                    .map(|values| f("radiation_efficiency", values))
                    .transpose()?,
                total_efficiency: data
                    .total_efficiency
                    .map(|values| f("total_efficiency", values))
                    .transpose()?,
                totals: data.totals,
            }),
        })
    }
}

/// One output's data. Probes and monitors have one result per terminal
/// (each port mode, each plane wave); S-parameters have one for the whole
/// run.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutputResult<A> {
    pub output: OutputId,
    pub name: String,
    /// The output's copy, in copy nodes; 0 when it is not copied.
    #[serde(default, skip_serializing_if = "is_zero_copy")]
    pub copy: u32,
    /// The terminal solved alone, or `None` for results of the whole run.
    pub terminal: Option<Terminal>,
    /// In a sweep, the point whose job made it, an index into the
    /// results' `points`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<usize>,
    pub data: OutputData<A>,
}

fn is_zero_copy(copy: &u32) -> bool {
    *copy == 0
}

impl<A> OutputResult<A> {
    /// The dataset name of one of this result's arrays, unique within the
    /// output: `values`, `e0m1.values` for mode 1 of excitation 0, and
    /// `c2.e0m1.values` in the output's copy 2.
    pub fn dataset(&self, array: &str) -> String {
        match self.copy {
            0 => dataset_name(self.terminal, array),
            copy => format!("c{copy}.{}", dataset_name(self.terminal, array)),
        }
    }
}

/// A dataset's name: `array` for results of a whole run, prefixed with the
/// terminal otherwise.
pub fn dataset_name(terminal: Option<Terminal>, array: &str) -> String {
    match terminal {
        Some(terminal) => format!("{terminal}.{array}"),
        None => array.to_owned(),
    }
}

/// A job's results. `Results<Array>` holds the data; `Results<ArrayRef>` is
/// the stored index clients read first.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Results<A> {
    pub outputs: Vec<OutputResult<A>>,

    /// What the setup asked its solver to tell about the run.
    #[serde(default = "Vec::new")]
    pub diagnostics: Vec<DiagnosticResult<A>>,

    /// What the job left out and why, such as outputs a combination
    /// cannot form.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,

    /// In a sweep, each point's parameter values, in order; results name
    /// theirs by index. A point that did not finish has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub points: Vec<Vec<super::ParameterValue>>,
}

impl<A> Default for Results<A> {
    fn default() -> Self {
        Self {
            outputs: Vec::new(),
            diagnostics: Vec::new(),
            warnings: Vec::new(),
            points: Vec::new(),
        }
    }
}

/// One diagnostic's data, from a run or from the whole job. Its contents
/// are the solver's own, so it is generic: named values and named arrays,
/// each array naming the arrays it is plotted against.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticResult<A> {
    /// The id the solver declared it under.
    pub id: String,
    pub name: String,

    /// The terminal of its run, or `None` for one of the whole job.
    pub terminal: Option<Terminal>,
    /// In a sweep, the point whose job made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<usize>,
    pub values: BTreeMap<String, DiagnosticValue>,
    pub arrays: BTreeMap<String, DiagnosticArray<A>>,
}

impl<A> DiagnosticResult<A> {
    pub fn new(id: &str, name: &str, terminal: Option<Terminal>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            terminal,
            point: None,
            values: BTreeMap::new(),
            arrays: BTreeMap::new(),
        }
    }

    /// Adds a number in the SI `unit` ("" for none).
    pub fn number(mut self, name: &str, value: f64, unit: &str) -> Self {
        self.values.insert(
            name.into(),
            DiagnosticValue::Number {
                value,
                unit: unit.into(),
            },
        );
        self
    }

    pub fn text(mut self, name: &str, text: impl Into<String>) -> Self {
        self.values
            .insert(name.into(), DiagnosticValue::Text(text.into()));
        self
    }

    /// Adds an array, plotted against the arrays named `axes`, one per
    /// dimension; an axis itself has none.
    pub fn array(mut self, name: &str, array: A, axes: &[&str]) -> Self {
        self.arrays.insert(
            name.into(),
            DiagnosticArray {
                array,
                axes: axes.iter().map(|&axis| axis.to_owned()).collect(),
            },
        );
        self
    }

    /// The dataset name of an array, unique within the diagnostic:
    /// `energy`, or `e0m1.energy` for mode 1 of excitation 0.
    pub fn dataset(&self, array: &str) -> String {
        dataset_name(self.terminal, array)
    }

    pub fn map<B, E>(
        self,
        mut f: impl FnMut(&str, A) -> Result<B, E>,
    ) -> Result<DiagnosticResult<B>, E> {
        let mut arrays = BTreeMap::new();
        for (name, entry) in self.arrays {
            let array = f(&name, entry.array)?;
            arrays.insert(
                name,
                DiagnosticArray {
                    array,
                    axes: entry.axes,
                },
            );
        }
        Ok(DiagnosticResult {
            id: self.id,
            name: self.name,
            terminal: self.terminal,
            point: self.point,
            values: self.values,
            arrays,
        })
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DiagnosticValue {
    /// In SI units; `unit` is "" for numbers without one.
    Number {
        value: f64,
        unit: String,
    },
    Text(String),
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticArray<A> {
    #[serde(flatten)]
    pub array: A,

    /// The names of the arrays its dimensions run along, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axes: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_signals_list_every_array_in_the_order_map_visits_them() {
        let array = |name: &str| Array::real(name, vec![]);
        let data = OutputData::PortSignals(PortSignals {
            terminals: vec![],
            reference_impedances: vec![],
            start: 0.0,
            step: 1.0,
            incident: array("incident"),
            outgoing: array("outgoing"),
            frequencies: array("frequencies"),
            incident_spectrum: array("incident_spectrum"),
            outgoing_spectrum: array("outgoing_spectrum"),
            incident_energy: Some(array("incident_energy")),
            outgoing_energy: Some(array("outgoing_energy")),
            tdr_impedance: Some(array("tdr_impedance")),
        });
        let listed: Vec<(&str, String)> = data
            .arrays()
            .into_iter()
            .map(|(name, array)| (name, array.unit.clone()))
            .collect();
        let mut visited = Vec::new();
        data.map(|name, array: Array| {
            visited.push((name, array.unit));
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(listed.len(), 8);
        assert_eq!(listed, visited);
        assert!(listed.iter().all(|(name, unit)| name == unit));
    }

    #[test]
    fn s_matrices_list_every_array_in_the_order_map_visits_them() {
        let array = |name: &str| Array::real(name, vec![]);
        let data = OutputData::SMatrix(SMatrix {
            terminals: vec![],
            reference_impedances: vec![],
            frequencies: array("frequencies"),
            values: array("values"),
            conversion: Some(ConversionData {
                modulation_frequency: 1.0,
                orders: array("conversion_orders"),
                frequencies: array("conversion_frequencies"),
                values: array("conversion"),
            }),
            wave_impedances: vec![],
            reference_phases: Some(array("reference_phases")),
            cutoff_frequencies: vec![],
            line_impedances: Some(array("line_impedances")),
            reference_impedance_spectrum: Some(array("reference_impedance_spectrum")),
            load_impedances: Some(array("load_impedances")),
            driven: vec![],
        });
        let listed: Vec<(&str, String)> = data
            .arrays()
            .into_iter()
            .map(|(name, array)| (name, array.unit.clone()))
            .collect();
        let mut visited = Vec::new();
        data.map(|name, array: Array| {
            visited.push((name, array.unit));
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(listed.len(), 9);
        assert_eq!(listed, visited);
        assert!(listed.iter().all(|(name, unit)| name == unit));
    }

    #[test]
    fn energy_balances_list_every_array_in_the_order_map_visits_them() {
        let array = |name: &str| Array::real(name, vec![]);
        let data = OutputData::EnergyBalance(EnergyBalance {
            frequencies: array("frequencies"),
            incident: array("incident"),
            port_terminals: vec![],
            ports: array("ports"),
            face_names: vec![],
            faces: array("faces"),
            material_ids: vec![],
            materials: array("materials"),
            element_ids: vec![],
            elements: Some(array("elements")),
            other_mode_ports: vec![],
            other_modes: Some(array("other_modes")),
            scattered: Some(array("scattered")),
            intensity: Some(array("intensity")),
            residual: array("residual"),
            radiation_efficiency: Some(array("radiation_efficiency")),
            total_efficiency: Some(array("total_efficiency")),
            totals: None,
        });
        let listed: Vec<(&str, String)> = data
            .arrays()
            .into_iter()
            .map(|(name, array)| (name, array.unit.clone()))
            .collect();
        let mut visited = Vec::new();
        data.map(|name, array: Array| {
            visited.push((name, array.unit));
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(listed.len(), 12);
        assert_eq!(listed, visited);
        assert!(listed.iter().all(|(name, unit)| name == unit));
    }
}
