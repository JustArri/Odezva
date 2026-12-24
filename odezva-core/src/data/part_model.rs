//! Part models: networks makers measured, kept by part number, and the one
//! impedance each gives an element between a part's two pads. See
//! `book/src/design/board-part-models.md`.

use crate::{
    data::touchstone_block::{BlockParameter, TouchstoneBlock},
    jobs::results::Complex,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, f64::consts::PI};

/// How far, in |S|, a two-port may stray from a part in series or in
/// shunt and still be read as one.
pub const SHAPE_TOLERANCE: f64 = 0.05;

/// A network as a Touchstone file gives it, in SI.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Network {
    pub parameter: BlockParameter,
    /// Ω: what S is referred to.
    pub reference_impedance: f64,
    /// 1 or 2.
    pub ports: usize,
    /// Hz, increasing.
    pub frequencies: Vec<f64>,
    /// One matrix per frequency, row by row: S₁₁, S₁₂, S₂₁, S₂₂ for two
    /// ports; Z in Ω and Y in S.
    pub values: Vec<Vec<Complex>>,
}

/// A part number's model: the network its maker measured.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartModel {
    /// The file it came from, for people.
    pub file_name: String,
    pub network: Network,
}

/// A project's part models, by part number.
pub type PartModels = BTreeMap<String, PartModel>;

/// A part model to keep: a Touchstone file's text, which the server reads.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartModelInput {
    pub file_name: String,
    pub content: String,
}

/// How a model's measurement was made.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measured {
    /// A one-port: the part's own impedance.
    OnePort,
    /// A two-port with the part in series between its ports.
    Series,
    /// A two-port with the part in shunt to ground.
    Shunt,
}

/// A part model as clients see it: what it holds and which elements name
/// it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartModelInfo {
    pub part_number: String,
    pub file_name: String,
    pub ports: usize,
    /// Hz: its first and last frequency.
    pub band: [f64; 2],
    /// How it was measured; absent when it can't be used, as `problem`
    /// says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<Measured>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The elements that name it.
    pub elements: Vec<String>,
}

/// Reads a Touchstone file of one or two ports, version 1 (`.s1p`,
/// `.s2p`, …) or 2.0: the option line `# <unit> <S|Y|Z> <MA|DB|RI> R
/// <Ω>`, its defaults GHz, S, MA and 50 Ω, then a frequency and the
/// matrix per point. `!` starts a comment. Version 1 Z and Y are
/// normalized by R, and its two-ports come as 11, 21, 12, 22; version 2.0
/// gives Z and Y in Ω and S, and its order as `[Two-Port Data Order]`.
pub fn read_touchstone(text: &str) -> Result<Network, String> {
    let mut unit = 1e9;
    let mut parameter = BlockParameter::S;
    let mut format = "ma";
    let mut reference = 50.0;
    let mut version2 = false;
    let mut ports: Option<usize> = None;
    let mut order_12_21 = false;
    let mut seen_options = false;
    let mut numbers = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.split('!').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let place = format!("line {}", index + 1);
        if line.starts_with('[') {
            let keyword = line.to_ascii_lowercase();
            let rest = |name: &str| keyword.strip_prefix(name).map(str::trim);
            if keyword.starts_with("[version]") {
                version2 = true;
            } else if let Some(count) = rest("[number of ports]") {
                ports = Some(
                    count
                        .parse()
                        .map_err(|_| format!("{place}: '{count}' is no number of ports"))?,
                );
            } else if let Some(order) = rest("[two-port data order]") {
                order_12_21 = order == "12_21";
            } else if let Some(values) = rest("[reference]") {
                if let Some(first) = values.split_whitespace().next() {
                    reference = first
                        .parse()
                        .map_err(|_| format!("{place}: '{first}' is no reference impedance"))?;
                }
            } else if let Some(format) = rest("[matrix format]")
                && format != "full"
            {
                return Err(format!(
                    "{place}: a {format} matrix can't be read; give the full matrix"
                ));
            }
            continue;
        }
        if let Some(options) = line.strip_prefix('#') {
            if seen_options {
                continue;
            }
            seen_options = true;
            let words: Vec<String> = options
                .split_whitespace()
                .map(str::to_ascii_lowercase)
                .collect();
            let mut k = 0;
            while k < words.len() {
                match words[k].as_str() {
                    "hz" => unit = 1.0,
                    "khz" => unit = 1e3,
                    "mhz" => unit = 1e6,
                    "ghz" => unit = 1e9,
                    "s" => parameter = BlockParameter::S,
                    "y" => parameter = BlockParameter::Y,
                    "z" => parameter = BlockParameter::Z,
                    word @ ("g" | "h") => {
                        return Err(format!(
                            "{place}: {} parameters can't be read",
                            word.to_ascii_uppercase()
                        ));
                    }
                    word @ ("ma" | "db" | "ri") => {
                        format = match word {
                            "ma" => "ma",
                            "db" => "db",
                            _ => "ri",
                        }
                    }
                    "r" => {
                        k += 1;
                        reference = words
                            .get(k)
                            .and_then(|word| word.parse().ok())
                            .ok_or_else(|| format!("{place}: R needs an impedance"))?;
                    }
                    word => return Err(format!("{place}: '{word}' is not a Touchstone option")),
                }
                k += 1;
            }
            continue;
        }
        for word in line
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|word| !word.is_empty())
        {
            let value: f64 = word
                .parse()
                .map_err(|_| format!("{place}: '{word}' is not a number"))?;
            numbers.push(value);
        }
    }
    if !(reference > 0.0) {
        return Err("the reference impedance must be above 0 Ω".into());
    }
    // A version 1 file says its ports by its extension only: by the count
    // of numbers per point.
    let ports = match ports {
        Some(ports) => ports,
        None if !numbers.len().is_multiple_of(9) => 1,
        None => one_or_two(&numbers),
    };
    if !(1..=2).contains(&ports) {
        return Err(format!(
            "the file has {ports} ports; a part model has one or two"
        ));
    }
    let per = 1 + 2 * ports * ports;
    if numbers.len() % per != 0 {
        return Err(format!(
            "a {ports}-port file has a frequency and {} numbers per point",
            per - 1
        ));
    }
    let complex = |a: f64, b: f64| match format {
        "ri" => Complex::new(a, b),
        "db" => Complex::cis(b * PI / 180.0) * 10f64.powf(a / 20.0),
        _ => Complex::cis(b * PI / 180.0) * a,
    };
    let mut frequencies = Vec::new();
    let mut values = Vec::new();
    for point in numbers.chunks(per) {
        frequencies.push(point[0] * unit);
        let mut matrix: Vec<Complex> = point[1..]
            .chunks(2)
            .map(|pair| {
                let value = complex(pair[0], pair[1]);
                match parameter {
                    BlockParameter::Z if !version2 => value * reference,
                    BlockParameter::Y if !version2 => value * (1.0 / reference),
                    _ => value,
                }
            })
            .collect();
        // Two-ports come 11, 21, 12, 22 unless the file says 12_21.
        if ports == 2 && !order_12_21 {
            matrix.swap(1, 2);
        }
        values.push(matrix);
    }
    if frequencies.len() < 2 {
        return Err("a part model needs at least two frequencies".into());
    }
    if frequencies.windows(2).any(|pair| !(pair[1] > pair[0])) {
        return Err("the frequencies must increase".into());
    }
    Ok(Network {
        parameter,
        reference_impedance: reference,
        ports,
        frequencies,
        values,
    })
}

/// One or two ports, for a version 1 file whose count of numbers fits
/// both: two when its frequencies rise read so, and not read as one.
fn one_or_two(numbers: &[f64]) -> usize {
    let rises = |per: usize| {
        numbers
            .chunks(per)
            .map(|point| point[0])
            .collect::<Vec<_>>()
            .windows(2)
            .all(|pair| pair[1] > pair[0])
    };
    if rises(9) && !rises(3) { 2 } else { 1 }
}

impl Network {
    /// Each point's S matrix, row by row.
    fn s_matrices(&self) -> Vec<Vec<Complex>> {
        let z0 = self.reference_impedance;
        let one = Complex::new(1.0, 0.0);
        self.values
            .iter()
            .map(|m| match (self.parameter, self.ports) {
                (BlockParameter::S, _) => m.clone(),
                (BlockParameter::Z, 1) => vec![(m[0] - one * z0) / (m[0] + one * z0)],
                (BlockParameter::Y, 1) => {
                    let y = m[0] * z0;
                    vec![(one - y) / (one + y)]
                }
                // S = (A − I)(A + I)⁻¹, A = Z/Z₀ or A = (Y Z₀)⁻¹.
                (parameter, _) => {
                    let mut a: [Complex; 4] = std::array::from_fn(|k| m[k] * (1.0 / z0));
                    if parameter == BlockParameter::Y {
                        a = inverse(std::array::from_fn(|k| m[k] * z0));
                    }
                    let minus = [a[0] - one, a[1], a[2], a[3] - one];
                    let plus = inverse([a[0] + one, a[1], a[2], a[3] + one]);
                    product(minus, plus).to_vec()
                }
            })
            .collect()
    }

    /// The one-port block a part of this network is, as the element
    /// between its pads, and how it was measured; why not, when the two
    /// ports look like neither a part in series nor one in shunt.
    pub fn element_block(&self) -> Result<(TouchstoneBlock, Measured), String> {
        let z0 = self.reference_impedance;
        let block = |parameter, values| TouchstoneBlock {
            parameter,
            reference_impedance: z0,
            frequencies: self.frequencies.clone(),
            values,
            max_order: 10,
            error_limit: 0.01,
            source: None,
        };
        if self.ports == 1 {
            let values = self.values.iter().map(|m| m[0]).collect();
            return Ok((block(self.parameter, values), Measured::OnePort));
        }
        let s = self.s_matrices();
        let one = Complex::new(1.0, 0.0);
        let worst = |f: &dyn Fn(&[Complex]) -> f64| s.iter().map(|m| f(m)).fold(0.0, f64::max);
        let through = |m: &[Complex]| (m[1] + m[2]) * 0.5;
        let symmetric = worst(&|m| (m[0] - m[3]).abs());
        let series = worst(&|m| (through(m) - (one - m[0])).abs());
        let shunt = worst(&|m| (through(m) - (one + m[0])).abs());
        if symmetric > SHAPE_TOLERANCE || series.min(shunt) > SHAPE_TOLERANCE {
            return Err(format!(
                "its two ports look like neither a part in series nor one in shunt: \
                 S₁₁ and S₂₂ differ by up to {symmetric:.3}, S₂₁ strays from 1 − S₁₁ by \
                 {series:.3} and from 1 + S₁₁ by {shunt:.3}, past {SHAPE_TOLERANCE}"
            ));
        }
        if series <= shunt {
            // Z = 2Z₀ (1 − S₂₁)/S₂₁.
            let values = s
                .iter()
                .map(|m| (one - through(m)) / through(m) * (2.0 * z0))
                .collect();
            Ok((block(BlockParameter::Z, values), Measured::Series))
        } else {
            // Y = 2 (1 − S₂₁)/(Z₀ S₂₁).
            let values = s
                .iter()
                .map(|m| (one - through(m)) / through(m) * (2.0 / z0))
                .collect();
            Ok((block(BlockParameter::Y, values), Measured::Shunt))
        }
    }
}

fn product(a: [Complex; 4], b: [Complex; 4]) -> [Complex; 4] {
    [
        a[0] * b[0] + a[1] * b[2],
        a[0] * b[1] + a[1] * b[3],
        a[2] * b[0] + a[3] * b[2],
        a[2] * b[1] + a[3] * b[3],
    ]
}

fn inverse(m: [Complex; 4]) -> [Complex; 4] {
    let det = m[0] * m[3] - m[1] * m[2];
    let zero = Complex::ZERO;
    [
        m[3] / det,
        (zero - m[1]) / det,
        (zero - m[2]) / det,
        m[0] / det,
    ]
}

/// A part of impedance `z` at `f`, measured between two 50 Ω ports in
/// series or in shunt at `ghz`, as a version 1 file in RI.
#[cfg(test)]
pub(crate) fn two_port_file(
    z: impl Fn(f64) -> Complex,
    shunt: bool,
    ghz: impl Iterator<Item = f64>,
) -> String {
    let mut text = String::from("! made up\n# GHz S RI R 50\n");
    for f in ghz {
        let z = z(f * 1e9);
        let one = Complex::new(1.0, 0.0);
        let (s11, s21) = if shunt {
            let y = one / z * 50.0;
            let d = y + one * 2.0;
            (Complex::ZERO - y / d, one * 2.0 / d)
        } else {
            let d = z + one * 100.0;
            (z / d, one * 100.0 / d)
        };
        text.push_str(&format!(
            "{f} {} {} {} {} {} {} {} {}\n",
            s11.re, s11.im, s21.re, s21.im, s21.re, s21.im, s11.re, s11.im
        ));
    }
    text
}

/// A capacitor's impedance with its loss and ESL.
#[cfg(test)]
pub(crate) fn capacitor(c: f64, esl: f64) -> impl Fn(f64) -> Complex {
    move |f: f64| {
        let w = 2.0 * PI * f;
        Complex::new(0.05, w * esl - 1.0 / (w * c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn two_port(z: impl Fn(f64) -> Complex, shunt: bool) -> String {
        two_port_file(z, shunt, (1..=20).map(|k| k as f64 * 0.5))
    }

    #[test]
    fn series_and_shunt_two_ports_give_the_parts_impedance() {
        let z = capacitor(10e-12, 0.4e-9);
        for shunt in [false, true] {
            let network = read_touchstone(&two_port(&z, shunt)).unwrap();
            assert_eq!(network.ports, 2);
            assert_eq!(network.frequencies[1], 1e9);
            let (block, measured) = network.element_block().unwrap();
            assert_eq!(
                measured,
                if shunt {
                    Measured::Shunt
                } else {
                    Measured::Series
                }
            );
            for (k, &f) in block.frequencies.iter().enumerate() {
                let got = match block.parameter {
                    BlockParameter::Z => block.values[k],
                    _ => Complex::new(1.0, 0.0) / block.values[k],
                };
                let want = z(f);
                assert!(
                    (got - want).abs() < 1e-6 * want.abs(),
                    "{f}: {got:?} vs {want:?}"
                );
            }
            assert!(block.fit().is_ok());
        }
    }

    #[test]
    fn files_read_in_their_versions_and_odd_two_ports_are_refused() {
        let one = read_touchstone("# MHz Z MA R 50\n100 1 90\n200 2 90\n").unwrap();
        assert_eq!(one.ports, 1);
        // Version 1 Z normalized: 50 Ω times j1.
        assert!((one.values[0][0] - Complex::new(0.0, 50.0)).abs() < 1e-9);
        let two = read_touchstone(
            "[Version] 2.0\n# GHz S RI R 50\n[Number of Ports] 2\n\
             [Two-Port Data Order] 12_21\n[Number of Frequencies] 2\n[Network Data]\n\
             1 0.1 0 0.2 0 0.3 0 0.4 0\n2 0.1 0 0.2 0 0.3 0 0.4 0\n[End]\n",
        )
        .unwrap();
        assert_eq!(two.values[0][1], Complex::new(0.2, 0.0));
        let (_, measured) = read_touchstone(&two_port(capacitor(1e-12, 0.0), false))
            .unwrap()
            .element_block()
            .unwrap();
        assert_eq!(measured, Measured::Series);
        // An amplifier's two-port is no part.
        let amplifier = "# GHz S RI R 50\n1 0.1 0 0.01 0 3 0 0.2 0\n2 0.1 0 0.01 0 3 0 0.2 0\n";
        let refused = read_touchstone(amplifier).unwrap().element_block();
        assert!(refused.unwrap_err().contains("neither"));
        assert!(
            read_touchstone("# GHz H MA\n")
                .unwrap_err()
                .contains("H parameters")
        );
    }
}
