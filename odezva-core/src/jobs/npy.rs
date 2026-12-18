//! NumPy `.npy` files, version 1.0: what `numpy.load` reads.
//!
//! Only what results need: little-endian `float64` and `complex128` in C
//! order. The reader accepts exactly what the writer produces.

use crate::jobs::results::{ArrayData, Complex, Dtype};
use std::io::{self, Read, Write};

const MAGIC: &[u8] = b"\x93NUMPY\x01\x00";
/// Magic, header length and header together are a multiple of this.
const ALIGNMENT: usize = 64;

fn descr(dtype: Dtype) -> &'static str {
    match dtype {
        Dtype::Real => "<f8",
        Dtype::Complex => "<c16",
    }
}

fn header(dtype: Dtype, shape: &[usize]) -> String {
    let shape = match shape {
        [single] => format!("({single},)"),
        _ => format!(
            "({})",
            shape
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    let mut header = format!(
        "{{'descr': '{}', 'fortran_order': False, 'shape': {shape}, }}",
        descr(dtype)
    );
    // Pad with spaces and end with a newline, as NumPy does.
    let unpadded = MAGIC.len() + 2 + header.len() + 1;
    header.push_str(&" ".repeat(unpadded.next_multiple_of(ALIGNMENT) - unpadded));
    header.push('\n');
    header
}

/// What an `.npy` file of `dtype` and `shape` starts with, up to its data.
pub fn preamble(dtype: Dtype, shape: &[usize]) -> io::Result<Vec<u8>> {
    let header = header(dtype, shape);
    let header_len = u16::try_from(header.len()).map_err(|_| {
        io::Error::new(io::ErrorKind::InvalidInput, "array has too many dimensions")
    })?;
    let mut bytes = Vec::with_capacity(MAGIC.len() + 2 + header.len());
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&header_len.to_le_bytes());
    bytes.extend_from_slice(header.as_bytes());
    Ok(bytes)
}

/// Writes `data` with `shape` as an `.npy` file.
pub fn write(mut writer: impl Write, shape: &[usize], data: &ArrayData) -> io::Result<()> {
    if shape.iter().product::<usize>() != data.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "array shape does not match its data",
        ));
    }
    if let ArrayData::Packed(packed) = data {
        return write(writer, shape, &packed.unpack());
    }
    writer.write_all(&preamble(data.dtype(), shape)?)?;

    let mut bytes = Vec::with_capacity(data.len() * 16);
    match data {
        ArrayData::Real(values) => {
            for value in values {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        ArrayData::Complex(values) => {
            for value in values {
                bytes.extend_from_slice(&value.re.to_le_bytes());
                bytes.extend_from_slice(&value.im.to_le_bytes());
            }
        }
        ArrayData::Packed(_) => unreachable!("unpacked above"),
    }
    writer.write_all(&bytes)
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// Reads an `.npy` file's preamble, leaving `reader` at its data: the
/// file's type and shape.
pub fn read_preamble(mut reader: impl Read) -> io::Result<(Dtype, Vec<usize>)> {
    let mut magic = [0; 8];
    reader.read_exact(&mut magic)?;
    if magic != MAGIC {
        return Err(invalid("not an .npy file of version 1.0"));
    }
    let mut header_len = [0; 2];
    reader.read_exact(&mut header_len)?;
    let mut header = vec![0; u16::from_le_bytes(header_len).into()];
    reader.read_exact(&mut header)?;
    let header = String::from_utf8(header).map_err(|_| invalid("header is not text"))?;

    let dtype = if header.contains("'descr': '<f8'") {
        Dtype::Real
    } else if header.contains("'descr': '<c16'") {
        Dtype::Complex
    } else {
        return Err(invalid("unsupported dtype"));
    };
    if !header.contains("'fortran_order': False") {
        return Err(invalid("only C order is supported"));
    }
    let shape = header
        .split_once("'shape': (")
        .and_then(|(_, rest)| rest.split_once(')'))
        .ok_or_else(|| invalid("header has no shape"))?
        .0
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| part.parse::<usize>().map_err(|_| invalid("invalid shape")))
        .collect::<io::Result<Vec<_>>>()?;
    Ok((dtype, shape))
}

/// Reads an `.npy` file written by [`write`]: its shape and data.
pub fn read(mut reader: impl Read) -> io::Result<(Vec<usize>, ArrayData)> {
    let (dtype, shape) = read_preamble(&mut reader)?;
    let count: usize = shape.iter().product();
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes)?;
    let numbers: Vec<f64> = bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| f64::from_le_bytes(*chunk))
        .collect();
    let data = match dtype {
        Dtype::Real => ArrayData::Real(numbers),
        Dtype::Complex => ArrayData::Complex(
            numbers
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[re, im]| Complex::new(re, im))
                .collect(),
        ),
    };
    if data.len() != count || bytes.len() % 8 != 0 {
        return Err(invalid("data does not match the shape"));
    }
    Ok((shape, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_is_aligned_and_numpy_shaped() {
        let header = header(Dtype::Real, &[3]);
        assert_eq!((MAGIC.len() + 2 + header.len()) % ALIGNMENT, 0);
        assert!(header.starts_with("{'descr': '<f8', 'fortran_order': False, 'shape': (3,), }"));
        assert!(header.ends_with('\n'));
        assert!(super::header(Dtype::Complex, &[2, 4]).contains("'shape': (2, 4)"));
    }

    #[test]
    fn arrays_round_trip() {
        for (shape, data) in [
            (vec![3], ArrayData::Real(vec![1.0, -2.5, 1e-12])),
            (
                vec![2, 2],
                ArrayData::Complex(vec![
                    Complex::new(1.0, 0.0),
                    Complex::new(0.0, 1.0),
                    Complex::new(-1.0, 2.0),
                    Complex::ZERO,
                ]),
            ),
            (vec![0], ArrayData::Real(Vec::new())),
        ] {
            let mut bytes = Vec::new();
            write(&mut bytes, &shape, &data).unwrap();
            assert_eq!(read(&bytes[..]).unwrap(), (shape, data));
        }
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// The bytes `numpy.save` writes for the same arrays (NumPy 1.x/2.x,
    /// format 1.0).
    #[test]
    fn files_match_numpy() {
        let mut real = Vec::new();
        write(&mut real, &[3], &ArrayData::Real(vec![1.0, -2.5, 1e-12])).unwrap();
        assert_eq!(
            hex(&real),
            format!(
                "934e554d5059010076007b276465736372273a20273c6638272c2027666f727472616e5f6f72646572\
                 273a2046616c73652c20277368617065273a2028332c292c207d{}0a\
                 000000000000f03f00000000000004c011ea2d819997713d",
                "20".repeat(60)
            )
        );

        let mut complex = Vec::new();
        let values = vec![
            Complex::new(1.0, 0.0),
            Complex::new(0.0, 1.0),
            Complex::new(-1.0, 2.0),
            Complex::ZERO,
        ];
        write(&mut complex, &[2, 2], &ArrayData::Complex(values)).unwrap();
        assert_eq!(
            hex(&complex),
            format!(
                "934e554d5059010076007b276465736372273a20273c633136272c2027666f727472616e5f6f726465\
                 72273a2046616c73652c20277368617065273a2028322c2032292c207d{}0a\
                 000000000000f03f00000000000000000000000000000000000000000000f03f\
                 000000000000f0bf000000000000004000000000000000000000000000000000",
                "20".repeat(57)
            )
        );
    }

    #[test]
    fn mismatched_shapes_are_rejected() {
        let error = write(Vec::new(), &[2], &ArrayData::Real(vec![1.0])).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
    }
}
