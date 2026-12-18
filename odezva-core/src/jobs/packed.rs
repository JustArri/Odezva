//! Arrays packed frame by frame: each frame (the array along its first axis;
//! an array without frames is one) in single precision or as integers of
//! its peak (or exactly), its bytes shuffled by significance and compressed with zstd.
//! Field monitors are kept and stored so, a tenth of their size in f64 or
//! less, and a reader takes any frame alone. A time monitor's frames may
//! go to a file as it records them ([`Packed::spilled`]), finished into the
//! stored file when the results are written.
//!
//! A packed file (`<dataset>.odz`) holds the chunks one after another, then
//! a JSON footer, then the footer's length as a little-endian `u64`:
//!
//! ```text
//! ODZARR01 | chunk 0 | chunk 1 | … | footer JSON | footer length (u64)
//! ```
//!
//! The footer gives the dtype, the shape, the encoding and each chunk's
//! offset, with the end of the last as the final one. A chunk is its scale
//! (`f64`, 1 in single precision) and a zstd frame of the shuffled values.

use super::results::{ArrayData, Complex, Dtype};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

pub const MAGIC: &[u8; 8] = b"ODZARR01";

/// The zstd level: past 3 a level costs much time for a few percent.
const LEVEL: i32 = 3;

/// How a packed array keeps its values: a field monitor's *precision*.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Encoding {
    /// `f64`, exact.
    Double,
    /// `f32`: 7 significant digits.
    #[default]
    Single,
    /// Integers in steps of each frame's peak over 2^(bits − 1) − 1, so off
    /// by at most half a step: 1.5·10⁻⁵ of the peak for 16 bits.
    Bits16,
    Bits12,
    Bits8,
}

impl Encoding {
    fn width(self) -> usize {
        match self {
            Encoding::Double => 8,
            Encoding::Single => 4,
            Encoding::Bits16 | Encoding::Bits12 => 2,
            Encoding::Bits8 => 1,
        }
    }

    /// Bits of an integer encoding.
    fn bits(self) -> Option<u32> {
        match self {
            Encoding::Double | Encoding::Single => None,
            Encoding::Bits16 => Some(16),
            Encoding::Bits12 => Some(12),
            Encoding::Bits8 => Some(8),
        }
    }
}

/// An array's frames, each packed as the recording took it: in memory, or
/// appended to a file as they come ([`Packed::spilled`]).
pub struct Packed {
    pub dtype: Dtype,
    pub encoding: Encoding,
    /// Values per frame.
    pub frame: usize,
    chunks: Chunks,
}

enum Chunks {
    Memory(Vec<Vec<u8>>),
    File(Spill),
}

/// Chunks in a file of their own: a packed file still without its footer.
/// Removed when dropped, unless saved.
struct Spill {
    path: PathBuf,
    file: File,
    /// Where each chunk starts, then where the last ends.
    offsets: Vec<u64>,
    /// The first write that failed: the rest are not written, and saving
    /// gives it back.
    error: Option<io::Error>,
    saved: bool,
}

impl Drop for Spill {
    fn drop(&mut self) {
        if !self.saved {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Packed {
    pub fn new(dtype: Dtype, encoding: Encoding, frame: usize) -> Self {
        Self {
            dtype,
            encoding,
            frame,
            chunks: Chunks::Memory(Vec::new()),
        }
    }

    /// An array whose chunks go to a new file in `dir` as they come, so
    /// they take no memory.
    pub fn spilled(dtype: Dtype, encoding: Encoding, frame: usize, dir: &Path) -> io::Result<Self> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "{}-{}.part",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let path = dir.join(name);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(MAGIC)?;
        Ok(Self {
            dtype,
            encoding,
            frame,
            chunks: Chunks::File(Spill {
                path,
                file,
                offsets: vec![MAGIC.len() as u64],
                error: None,
                saved: false,
            }),
        })
    }

    /// Packs `data` whole, `frame` values a chunk.
    pub fn of(data: &ArrayData, encoding: Encoding, frame: usize) -> Self {
        let mut packed = Self::new(data.dtype(), encoding, frame);
        match data {
            ArrayData::Real(values) => {
                for chunk in values.chunks(frame.max(1)) {
                    packed.push_real(chunk);
                }
            }
            ArrayData::Complex(values) => {
                for chunk in values.chunks(frame.max(1)) {
                    packed.push_complex(chunk);
                }
            }
            ArrayData::Packed(other) => {
                for chunk in 0..other.count() {
                    match other.unpack_chunk(chunk) {
                        ArrayData::Real(values) => packed.push_real(&values),
                        ArrayData::Complex(values) => packed.push_complex(&values),
                        ArrayData::Packed(_) => unreachable!("a chunk unpacks plain"),
                    }
                }
            }
        }
        packed
    }

    /// Whether its chunks are in a file rather than in memory.
    pub fn is_spilled(&self) -> bool {
        matches!(self.chunks, Chunks::File(_))
    }

    /// Frames packed.
    pub fn count(&self) -> usize {
        match &self.chunks {
            Chunks::Memory(chunks) => chunks.len(),
            Chunks::File(spill) => spill.offsets.len() - 1,
        }
    }

    /// Values over every frame.
    pub fn len(&self) -> usize {
        self.count() * self.frame
    }

    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }

    /// The packed size, bytes.
    pub fn bytes(&self) -> usize {
        match &self.chunks {
            Chunks::Memory(chunks) => chunks.iter().map(Vec::len).sum(),
            Chunks::File(spill) => {
                (spill.offsets[spill.offsets.len() - 1] - spill.offsets[0]) as usize
            }
        }
    }

    pub fn push_real(&mut self, values: &[f64]) {
        debug_assert_eq!(self.dtype, Dtype::Real);
        debug_assert_eq!(values.len(), self.frame);
        self.push(pack(values, self.encoding));
    }

    pub fn push_complex(&mut self, values: &[Complex]) {
        debug_assert_eq!(self.dtype, Dtype::Complex);
        debug_assert_eq!(values.len(), self.frame);
        let flat: Vec<f64> = values.iter().flat_map(|c| [c.re, c.im]).collect();
        self.push(pack(&flat, self.encoding));
    }

    fn push(&mut self, chunk: Vec<u8>) {
        match &mut self.chunks {
            Chunks::Memory(chunks) => chunks.push(chunk),
            Chunks::File(spill) => {
                if spill.error.is_some() {
                    return;
                }
                let end = spill.offsets[spill.offsets.len() - 1];
                // At the end: reads in between move the cursor.
                let written = spill
                    .file
                    .seek(SeekFrom::Start(end))
                    .and_then(|_| spill.file.write_all(&chunk));
                match written {
                    Ok(()) => spill.offsets.push(end + chunk.len() as u64),
                    Err(error) => spill.error = Some(error),
                }
            }
        }
    }

    /// Chunk `chunk`'s bytes.
    fn chunk(&self, chunk: usize) -> io::Result<Cow<'_, [u8]>> {
        match &self.chunks {
            Chunks::Memory(chunks) => Ok(Cow::Borrowed(&chunks[chunk])),
            Chunks::File(spill) => {
                let (start, end) = (spill.offsets[chunk], spill.offsets[chunk + 1]);
                let mut file = File::open(&spill.path)?;
                file.seek(SeekFrom::Start(start))?;
                let mut bytes = vec![0u8; (end - start) as usize];
                file.read_exact(&mut bytes)?;
                Ok(Cow::Owned(bytes))
            }
        }
    }

    /// One frame's values.
    ///
    /// # Panics
    ///
    /// When a spilled chunk cannot be read back.
    pub fn unpack_chunk(&self, chunk: usize) -> ArrayData {
        let numbers = self.frame * self.width();
        let bytes = self.chunk(chunk).expect("a packed chunk reads back");
        let values = unpack(&bytes, self.encoding, numbers).expect("a chunk packed here unpacks");
        plain(self.dtype, values)
    }

    /// Every value, plain.
    ///
    /// # Panics
    ///
    /// When a spilled chunk cannot be read back.
    pub fn unpack(&self) -> ArrayData {
        let numbers = self.frame * self.width();
        let mut all = Vec::with_capacity(self.count() * numbers);
        for chunk in 0..self.count() {
            let bytes = self.chunk(chunk).expect("a packed chunk reads back");
            all.extend(
                unpack(&bytes, self.encoding, numbers).expect("a chunk packed here unpacks"),
            );
        }
        plain(self.dtype, all)
    }

    /// Numbers per value: 2 for complex.
    fn width(&self) -> usize {
        match self.dtype {
            Dtype::Real => 1,
            Dtype::Complex => 2,
        }
    }

    fn footer(&self, shape: &[usize], offsets: Vec<u64>) -> io::Result<Vec<u8>> {
        let mut footer = serde_json::to_vec(&Footer {
            dtype: self.dtype,
            shape: shape.to_vec(),
            encoding: self.encoding,
            frame: self.frame,
            offsets,
        })?;
        let length = footer.len() as u64;
        footer.extend_from_slice(&length.to_le_bytes());
        Ok(footer)
    }

    /// Writes the packed file of an array of `shape`.
    pub fn write(&self, mut writer: impl Write, shape: &[usize]) -> io::Result<()> {
        writer.write_all(MAGIC)?;
        let mut offsets = Vec::with_capacity(self.count() + 1);
        let mut at = MAGIC.len() as u64;
        for chunk in 0..self.count() {
            let bytes = self.chunk(chunk)?;
            offsets.push(at);
            writer.write_all(&bytes)?;
            at += bytes.len() as u64;
        }
        offsets.push(at);
        writer.write_all(&self.footer(shape, offsets)?)
    }

    /// Saves the packed file of an array of `shape` as `path`: a spilled
    /// array's own file, finished and moved there.
    pub fn save(self, path: &Path, shape: &[usize]) -> io::Result<()> {
        let footer = self.footer(
            shape,
            match &self.chunks {
                Chunks::File(spill) => spill.offsets.clone(),
                Chunks::Memory(_) => Vec::new(),
            },
        )?;
        let Chunks::File(mut spill) = self.chunks else {
            let mut file = BufWriter::new(File::create(path)?);
            self.write(&mut file, shape)?;
            return file.flush();
        };
        if let Some(error) = spill.error.take() {
            return Err(error);
        }
        let end = spill.offsets[spill.offsets.len() - 1];
        spill.file.seek(SeekFrom::Start(end))?;
        spill.file.write_all(&footer)?;
        spill.file.sync_data()?;
        if fs::rename(&spill.path, path).is_err() {
            // Another file system.
            fs::copy(&spill.path, path)?;
            return Ok(());
        }
        spill.saved = true;
        Ok(())
    }
}

impl Clone for Packed {
    /// A spilled array's copy is in memory.
    fn clone(&self) -> Self {
        let chunks = match &self.chunks {
            Chunks::Memory(chunks) => chunks.clone(),
            Chunks::File(_) => (0..self.count())
                .map(|chunk| {
                    self.chunk(chunk)
                        .expect("a packed chunk reads back")
                        .into_owned()
                })
                .collect(),
        };
        Self {
            dtype: self.dtype,
            encoding: self.encoding,
            frame: self.frame,
            chunks: Chunks::Memory(chunks),
        }
    }
}

impl PartialEq for Packed {
    fn eq(&self, other: &Self) -> bool {
        self.dtype == other.dtype
            && self.encoding == other.encoding
            && self.frame == other.frame
            && self.count() == other.count()
            && (0..self.count()).all(|chunk| match (self.chunk(chunk), other.chunk(chunk)) {
                (Ok(a), Ok(b)) => a == b,
                _ => false,
            })
    }
}

impl fmt::Debug for Packed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Packed")
            .field("dtype", &self.dtype)
            .field("encoding", &self.encoding)
            .field("frame", &self.frame)
            .field("frames", &self.count())
            .field("bytes", &self.bytes())
            .field("spilled", &self.is_spilled())
            .finish()
    }
}

/// What a packed file says of its array.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Footer {
    pub dtype: Dtype,
    pub shape: Vec<usize>,
    pub encoding: Encoding,
    /// Values per chunk.
    pub frame: usize,
    /// Each chunk's offset in the file, then the end of the last.
    pub offsets: Vec<u64>,
}

impl Footer {
    /// Reads the footer of a packed file.
    pub fn read(mut file: impl Read + Seek) -> io::Result<Self> {
        let mut magic = [0u8; 8];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(invalid("not a packed array"));
        }
        let end = file.seek(SeekFrom::End(-8))?;
        let mut length = [0u8; 8];
        file.read_exact(&mut length)?;
        let length = u64::from_le_bytes(length);
        let start = end
            .checked_sub(length)
            .ok_or_else(|| invalid("a packed array's footer runs past its start"))?;
        file.seek(SeekFrom::Start(start))?;
        let mut footer = vec![0u8; length as usize];
        file.read_exact(&mut footer)?;
        let footer: Footer = serde_json::from_slice(&footer)?;
        let values: usize = footer.shape.iter().product();
        if footer.frame * (footer.offsets.len().saturating_sub(1)) != values {
            return Err(invalid("a packed array's chunks do not make its shape"));
        }
        Ok(footer)
    }

    pub fn chunks(&self) -> usize {
        self.offsets.len() - 1
    }

    /// Chunk `chunk`'s values, read from the file.
    pub fn read_chunk(&self, mut file: impl Read + Seek, chunk: usize) -> io::Result<ArrayData> {
        let (start, end) = (self.offsets[chunk], self.offsets[chunk + 1]);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![0u8; (end - start) as usize];
        file.read_exact(&mut bytes)?;
        let width = match self.dtype {
            Dtype::Real => 1,
            Dtype::Complex => 2,
        };
        let values = unpack(&bytes, self.encoding, self.frame * width)?;
        Ok(plain(self.dtype, values))
    }

    /// Every value, plain.
    pub fn read_all(&self, mut file: impl Read + Seek) -> io::Result<ArrayData> {
        let mut real = Vec::new();
        let mut complex = Vec::new();
        for chunk in 0..self.chunks() {
            match self.read_chunk(&mut file, chunk)? {
                ArrayData::Real(values) => real.extend(values),
                ArrayData::Complex(values) => complex.extend(values),
                ArrayData::Packed(_) => unreachable!("a chunk reads plain"),
            }
        }
        Ok(match self.dtype {
            Dtype::Real => ArrayData::Real(real),
            Dtype::Complex => ArrayData::Complex(complex),
        })
    }
}

fn plain(dtype: Dtype, values: Vec<f64>) -> ArrayData {
    match dtype {
        Dtype::Real => ArrayData::Real(values),
        Dtype::Complex => ArrayData::Complex(
            values
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[re, im]| Complex::new(re, im))
                .collect(),
        ),
    }
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// The bytes of `bytes`, `width` to a value, grouped by significance: every
/// value's first byte, then every value's second, and so on.
fn shuffle(bytes: &[u8], width: usize) -> Vec<u8> {
    let count = bytes.len() / width;
    let mut out = vec![0u8; bytes.len()];
    for (i, value) in bytes.chunks_exact(width).enumerate() {
        for (b, &byte) in value.iter().enumerate() {
            out[b * count + i] = byte;
        }
    }
    out
}

fn unshuffle(bytes: &[u8], width: usize) -> Vec<u8> {
    let count = bytes.len() / width;
    let mut out = vec![0u8; bytes.len()];
    for i in 0..count {
        for b in 0..width {
            out[i * width + b] = bytes[b * count + i];
        }
    }
    out
}

fn pack(values: &[f64], encoding: Encoding) -> Vec<u8> {
    let (scale, raw) = match encoding.bits() {
        None if encoding == Encoding::Double => {
            (1.0, values.iter().flat_map(|&v| v.to_le_bytes()).collect())
        }
        None => (
            1.0,
            values
                .iter()
                .flat_map(|&v| (v as f32).to_le_bytes())
                .collect::<Vec<u8>>(),
        ),
        Some(bits) => {
            let top = ((1u32 << (bits - 1)) - 1) as f64;
            let peak = values
                .iter()
                .filter(|v| v.is_finite())
                .fold(0.0, |peak: f64, v| peak.max(v.abs()));
            let scale = if peak > 0.0 { peak / top } else { 1.0 };
            let step = |v: f64| {
                if v.is_finite() {
                    (v / scale).round().clamp(-top, top)
                } else {
                    0.0
                }
            };
            let raw = if encoding.width() == 1 {
                values.iter().map(|&v| step(v) as i8 as u8).collect()
            } else {
                values
                    .iter()
                    .flat_map(|&v| (step(v) as i16).to_le_bytes())
                    .collect()
            };
            (scale, raw)
        }
    };
    let compressed = zstd::bulk::compress(&shuffle(&raw, encoding.width()), LEVEL)
        .expect("compressing in memory does not fail");
    let mut chunk = Vec::with_capacity(8 + compressed.len());
    chunk.extend_from_slice(&scale.to_le_bytes());
    chunk.extend_from_slice(&compressed);
    chunk
}

fn unpack(chunk: &[u8], encoding: Encoding, numbers: usize) -> io::Result<Vec<f64>> {
    let (scale, compressed) = chunk
        .split_first_chunk::<8>()
        .ok_or_else(|| invalid("a packed chunk is too short"))?;
    let scale = f64::from_le_bytes(*scale);
    let width = encoding.width();
    let raw = unshuffle(&zstd::bulk::decompress(compressed, numbers * width)?, width);
    if raw.len() != numbers * width {
        return Err(invalid("a packed chunk holds another number of values"));
    }
    Ok(match encoding {
        Encoding::Double => raw
            .as_chunks::<8>()
            .0
            .iter()
            .map(|&b| f64::from_le_bytes(b))
            .collect(),
        Encoding::Single => raw
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&b| f32::from_le_bytes(b) as f64)
            .collect(),
        Encoding::Bits8 => raw.iter().map(|&b| b as i8 as f64 * scale).collect(),
        Encoding::Bits16 | Encoding::Bits12 => raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| i16::from_le_bytes(b) as f64 * scale)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(n: usize, phase: f64) -> Vec<f64> {
        (0..n)
            .map(|i| (i as f64 * 0.05 + phase).sin() * 3.0)
            .collect()
    }

    #[test]
    fn frames_pack_and_unpack_within_their_encoding() {
        for (encoding, tolerance) in [
            (Encoding::Double, 0.0),
            (Encoding::Single, 3.0 * 6e-8),
            (Encoding::Bits16, 3.0 / 32767.0 / 2.0 + 1e-12),
            (Encoding::Bits12, 3.0 / 2047.0 / 2.0 + 1e-12),
            (Encoding::Bits8, 3.0 / 127.0 / 2.0 + 1e-12),
        ] {
            let mut packed = Packed::new(Dtype::Real, encoding, 1000);
            let frames: Vec<Vec<f64>> = (0..4).map(|f| wave(1000, f as f64)).collect();
            for frame in &frames {
                packed.push_real(frame);
            }
            let ArrayData::Real(values) = packed.unpack() else {
                panic!("real")
            };
            let expected: Vec<f64> = frames.concat();
            let worst = values
                .iter()
                .zip(&expected)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f64::max);
            assert!(worst <= tolerance, "{encoding:?}: off by {worst}");
            assert!(packed.bytes() < 4000 * 8, "{encoding:?} does not shrink");
        }
    }

    #[test]
    fn a_packed_file_reads_back_frame_by_frame() {
        let values: Vec<Complex> = (0..60)
            .map(|i| Complex::new(i as f64, -(i as f64) / 2.0))
            .collect();
        let packed = Packed::of(&ArrayData::Complex(values.clone()), Encoding::Single, 20);
        let mut file = io::Cursor::new(Vec::new());
        packed.write(&mut file, &[3, 4, 5]).unwrap();
        let footer = Footer::read(&mut file).unwrap();
        assert_eq!(footer.shape, [3, 4, 5]);
        assert_eq!(footer.chunks(), 3);
        let ArrayData::Complex(second) = footer.read_chunk(&mut file, 1).unwrap() else {
            panic!("complex")
        };
        assert_eq!(second, values[20..40]);
        assert_eq!(
            footer.read_all(&mut file).unwrap(),
            ArrayData::Complex(values)
        );
    }

    #[test]
    fn packed_values_travel_as_json_and_pack_again_alike() {
        use super::super::results::Array;
        let mut packed = Packed::new(Dtype::Real, Encoding::Bits12, 50);
        for frame in 0..3 {
            packed.push_real(&wave(50, frame as f64 * 0.3));
        }
        let array = Array::new(vec![3, 50], "V/m", ArrayData::Packed(packed.clone()));
        let json = serde_json::to_string(&array).unwrap();
        assert!(json.contains(r#""encoding":"bits12","frame":50"#), "{json}");
        let back: Array = serde_json::from_str(&json).unwrap();
        let ArrayData::Packed(again) = &back.data else {
            panic!("packed again")
        };
        assert_eq!(again.unpack(), packed.unpack());
        let plain: Array =
            serde_json::from_str(r#"{"shape":[2],"unit":"","dtype":"real","values":[1.0,2.0]}"#)
                .unwrap();
        assert_eq!(plain.data, ArrayData::Real(vec![1.0, 2.0]));
    }

    #[test]
    fn spilled_frames_live_in_a_file_until_saved() {
        let dir = std::env::temp_dir().join(format!("odezva-spill-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let parts = || fs::read_dir(&dir).unwrap().count();
        let frames: Vec<Vec<f64>> = (0..5).map(|f| wave(300, f as f64)).collect();
        let mut memory = Packed::new(Dtype::Real, Encoding::Bits16, 300);
        let mut spilled = Packed::spilled(Dtype::Real, Encoding::Bits16, 300, &dir).unwrap();
        for frame in &frames {
            memory.push_real(frame);
            spilled.push_real(frame);
            // Reads between pushes leave appending alone.
            assert_eq!(spilled.unpack_chunk(0), memory.unpack_chunk(0));
        }
        assert!(spilled.is_spilled());
        assert_eq!(spilled.count(), 5);
        assert_eq!(spilled.bytes(), memory.bytes());
        assert_eq!(spilled, memory);
        assert_eq!(spilled.unpack(), memory.unpack());
        assert!(!spilled.clone().is_spilled());

        let path = dir.join("x.odz");
        spilled.save(&path, &[5, 300]).unwrap();
        assert_eq!(parts(), 1, "the part file became the stored one");
        let mut file = File::open(&path).unwrap();
        let footer = Footer::read(&mut file).unwrap();
        assert_eq!(footer.read_all(&mut file).unwrap(), memory.unpack());

        // Unsaved, it leaves nothing behind.
        let dropped = Packed::spilled(Dtype::Real, Encoding::Single, 3, &dir).unwrap();
        assert_eq!(parts(), 2);
        drop(dropped);
        assert_eq!(parts(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }
}
