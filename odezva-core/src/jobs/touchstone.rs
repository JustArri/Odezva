//! Touchstone files (version 1 and 2.0) of network matrices, and MDIF
//! files of a sweep's. See `book/src/design/touchstone.md`.

use crate::{
    data::units::FrequencyUnit,
    jobs::{network::NetworkParameters, results::Complex},
};
use serde::{Deserialize, Serialize};
use std::fmt::Write;

/// How each complex entry is written.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchstoneFormat {
    /// Magnitude and angle in degrees.
    #[default]
    Ma,
    /// 20 log₁₀ of the magnitude, and the angle in degrees.
    Db,
    /// Real and imaginary parts.
    Ri,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchstoneVersion {
    /// One reference impedance for every port; Z and Y normalized by it.
    #[serde(rename = "1")]
    One,
    /// A reference impedance per port; Z and Y in Ω and S.
    #[serde(rename = "2")]
    Two,
}

/// What a Touchstone export asks for; see `book/src/design/touchstone.md`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TouchstoneOptions {
    pub parameters: NetworkParameters,
    pub format: TouchstoneFormat,
    /// Absent: 1 where one reference impedance serves every port, else 2.
    pub version: Option<TouchstoneVersion>,
    /// Ω, one per port or one for all.
    pub reference_impedances: Option<Vec<f64>>,
    /// Absent: the project's, GHz for THz.
    pub frequency_unit: Option<FrequencyUnit>,
}

/// A network matrix to write.
pub struct Touchstone<'a> {
    pub parameters: NetworkParameters,
    pub format: TouchstoneFormat,
    pub version: TouchstoneVersion,
    /// Hz, kHz, MHz or GHz.
    pub unit: FrequencyUnit,
    /// Hz.
    pub frequencies: &'a [f64],
    /// `[frequencies, n, n]`, row-major; Z in Ω and Y in S.
    pub values: &'a [Complex],
    /// Ω, one per port: what S is referred to; for Z and Y in version 1,
    /// the one impedance they are normalized by, the same for every port.
    pub references: &'a [f64],
    /// Header lines, written as `!` comments.
    pub comments: &'a [String],
}

impl Touchstone<'_> {
    /// The file name extension: `s2p`, `z3p`, …, or `ts` for version 2.0.
    pub fn extension(&self) -> String {
        match self.version {
            TouchstoneVersion::One => format!(
                "{}{}p",
                letter(self.parameters).to_lowercase(),
                self.references.len()
            ),
            TouchstoneVersion::Two => "ts".to_owned(),
        }
    }

    pub fn write(&self) -> String {
        let n = self.references.len();
        let mut file = String::new();
        for comment in self.comments {
            for line in comment.lines() {
                let _ = writeln!(file, "! {line}");
            }
        }
        let two = self.version == TouchstoneVersion::Two;
        if two {
            let _ = writeln!(file, "[Version] 2.0");
        }
        let _ = writeln!(file, "{}", self.option_line());
        if two {
            let _ = writeln!(file, "[Number of Ports] {n}");
            if n == 2 {
                let _ = writeln!(file, "[Two-Port Data Order] 21_12");
            }
            let _ = writeln!(file, "[Number of Frequencies] {}", self.frequencies.len());
            if self.parameters == NetworkParameters::S {
                let references: Vec<String> = self.references.iter().map(|&r| number(r)).collect();
                let _ = writeln!(file, "[Reference] {}", references.join(" "));
            }
            let _ = writeln!(file, "[Matrix Format] Full");
            let _ = writeln!(file, "[Network Data]");
        }
        let scale = self.unit.si_factor();
        for (k, &frequency) in self.frequencies.iter().enumerate() {
            let matrix = &self.values[k * n * n..(k + 1) * n * n];
            let entry = |i: usize, j: usize| self.pair(self.normalized(matrix[i * n + j]));
            let frequency = number(frequency / scale);
            if n == 2 {
                let order = [(0, 0), (1, 0), (0, 1), (1, 1)];
                let pairs: Vec<String> = order.iter().map(|&(i, j)| entry(i, j)).collect();
                let _ = writeln!(file, "{frequency} {}", pairs.join(" "));
                continue;
            }
            for i in 0..n {
                for (chunk, columns) in (0..n).collect::<Vec<_>>().chunks(4).enumerate() {
                    let pairs: Vec<String> = columns.iter().map(|&j| entry(i, j)).collect();
                    let lead = if i == 0 && chunk == 0 {
                        frequency.clone()
                    } else {
                        " ".repeat(frequency.len())
                    };
                    let _ = writeln!(file, "{lead} {}", pairs.join(" "));
                }
            }
        }
        if two {
            let _ = writeln!(file, "[End]");
        }
        file
    }

    /// `# GHz S MA`, and in version 1 the reference impedance, `R 50`.
    fn option_line(&self) -> String {
        let format = match self.format {
            TouchstoneFormat::Ma => "MA",
            TouchstoneFormat::Db => "DB",
            TouchstoneFormat::Ri => "RI",
        };
        let mut option = format!(
            "# {} {} {format}",
            self.unit.symbol(),
            letter(self.parameters)
        );
        if self.version == TouchstoneVersion::One
            && let Some(r) = self.references.first()
        {
            let _ = write!(option, " R {}", number(*r));
        }
        option
    }

    /// The matrix as an MDIF data block, which takes version 1's option
    /// line: a `%` line naming the columns of each matrix row, `nijx nijy`
    /// (a two-port's on one line, S21 before S12 as in Touchstone), and
    /// each frequency's rows below them.
    fn mdif_block(&self, file: &mut String) {
        let n = self.references.len();
        let _ = writeln!(file, "BEGIN ACDATA");
        let _ = writeln!(file, "{}", self.option_line());
        let rows: Vec<Vec<(usize, usize)>> = if n == 2 {
            vec![vec![(0, 0), (1, 0), (0, 1), (1, 1)]]
        } else {
            (0..n).map(|i| (0..n).map(|j| (i, j)).collect()).collect()
        };
        for (index, row) in rows.iter().enumerate() {
            let names: Vec<String> = row
                .iter()
                .map(|&(i, j)| format!("n{}{}x n{}{}y", i + 1, j + 1, i + 1, j + 1))
                .collect();
            let lead = if index == 0 { "% F" } else { "%" };
            let _ = writeln!(file, "{lead} {}", names.join(" "));
        }
        let scale = self.unit.si_factor();
        for (k, &frequency) in self.frequencies.iter().enumerate() {
            let matrix = &self.values[k * n * n..(k + 1) * n * n];
            for (index, row) in rows.iter().enumerate() {
                let pairs: Vec<String> = row
                    .iter()
                    .map(|&(i, j)| self.pair(self.normalized(matrix[i * n + j])))
                    .collect();
                match index {
                    0 => {
                        let _ = writeln!(file, "{} {}", number(frequency / scale), pairs.join(" "));
                    }
                    _ => {
                        let _ = writeln!(file, "{}", pairs.join(" "));
                    }
                }
            }
        }
        let _ = writeln!(file, "END");
    }

    /// Z and Y of version 1 divided and multiplied by its impedance.
    fn normalized(&self, value: Complex) -> Complex {
        let r = self.references.first().copied().unwrap_or(1.0);
        match (self.version, self.parameters) {
            (TouchstoneVersion::One, NetworkParameters::Z) => value * (1.0 / r),
            (TouchstoneVersion::One, NetworkParameters::Y) => value * r,
            _ => value,
        }
    }

    fn pair(&self, value: Complex) -> String {
        let degrees = value.arg().to_degrees();
        let (first, second) = match self.format {
            TouchstoneFormat::Ma => (value.abs(), degrees),
            TouchstoneFormat::Db => (20.0 * value.abs().log10(), degrees),
            TouchstoneFormat::Ri => (value.re, value.im),
        };
        format!("{} {}", number(first), number(second))
    }
}

/// A parameter's value in an MDIF `VAR` line.
#[derive(Debug, Clone, PartialEq)]
pub enum VarValue {
    Number(f64),
    Text(String),
}

/// A sweep's networks in one MDIF file: a block per point, each after
/// its point's parameter values.
pub struct Mdif<'a> {
    /// Header lines, written as `!` comments.
    pub comments: &'a [String],
    /// Each point's values, and its network as version 1 Touchstone
    /// would hold it.
    pub blocks: Vec<(Vec<(String, VarValue)>, Touchstone<'a>)>,
}

impl Mdif<'_> {
    pub fn write(&self) -> String {
        let mut file = String::new();
        for comment in self.comments {
            for line in comment.lines() {
                let _ = writeln!(file, "! {line}");
            }
        }
        for (values, network) in &self.blocks {
            let _ = writeln!(file);
            for (name, value) in values {
                let value = match value {
                    VarValue::Number(value) => number(*value),
                    VarValue::Text(text) => format!("\"{}\"", text.replace('"', "'")),
                };
                let _ = writeln!(file, "VAR {name} = {value}");
            }
            network.mdif_block(&mut file);
        }
        file
    }
}

fn letter(parameters: NetworkParameters) -> &'static str {
    match parameters {
        NetworkParameters::S => "S",
        NetworkParameters::Z => "Z",
        NetworkParameters::Y => "Y",
    }
}

/// Ten significant digits, without trailing zeros.
fn number(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    let rounded: f64 = format!("{value:.9e}").parse().unwrap_or(value);
    let size = rounded.abs();
    if size != 0.0 && !(1e-4..1e10).contains(&size) {
        format!("{rounded:e}")
    } else {
        rounded.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every number of the data lines, in order, after the frequency.
    fn data(file: &str) -> Vec<Vec<f64>> {
        file.lines()
            .filter(|line| !line.starts_with(['!', '#', '[']))
            .map(|line| {
                line.split_whitespace()
                    .map(|word| word.parse().unwrap())
                    .collect()
            })
            .collect()
    }

    fn two_port() -> Vec<Complex> {
        // S11, S12, S21, S22.
        vec![
            Complex::new(0.1, -0.2),
            Complex::new(0.3, 0.4),
            Complex::new(-0.5, 0.6),
            Complex::new(0.0, -0.7),
        ]
    }

    fn file(
        parameters: NetworkParameters,
        format: TouchstoneFormat,
        version: TouchstoneVersion,
        values: &[Complex],
        references: &[f64],
    ) -> String {
        Touchstone {
            parameters,
            format,
            version,
            unit: FrequencyUnit::Gigahertz,
            frequencies: &[1.5e9],
            values,
            references,
            comments: &["Odezva".to_owned(), "Port 1: p1\nPort 2: p2".to_owned()],
        }
        .write()
    }

    #[test]
    fn a_two_port_is_one_line_in_the_order_11_21_12_22() {
        let s = two_port();
        let ri = file(
            NetworkParameters::S,
            TouchstoneFormat::Ri,
            TouchstoneVersion::One,
            &s,
            &[50.0, 50.0],
        );
        let lines: Vec<&str> = ri.lines().collect();
        assert_eq!(
            lines[..4],
            [
                "! Odezva",
                "! Port 1: p1",
                "! Port 2: p2",
                "# GHz S RI R 50"
            ]
        );
        assert_eq!(
            data(&ri),
            [vec![1.5, 0.1, -0.2, -0.5, 0.6, 0.3, 0.4, 0.0, -0.7]]
        );

        let ma = data(&file(
            NetworkParameters::S,
            TouchstoneFormat::Ma,
            TouchstoneVersion::One,
            &s,
            &[50.0, 50.0],
        ));
        let db = data(&file(
            NetworkParameters::S,
            TouchstoneFormat::Db,
            TouchstoneVersion::One,
            &s,
            &[50.0, 50.0],
        ));
        for (k, &(i, j)) in [(0, 0), (1, 0), (0, 1), (1, 1)].iter().enumerate() {
            let expected = s[i * 2 + j];
            let from_ma = Complex::cis(ma[0][2 + 2 * k].to_radians()) * ma[0][1 + 2 * k];
            let magnitude = 10f64.powf(db[0][1 + 2 * k] / 20.0);
            let from_db = Complex::cis(db[0][2 + 2 * k].to_radians()) * magnitude;
            assert!((from_ma - expected).abs() < 1e-9, "MA S{}{}", i + 1, j + 1);
            assert!((from_db - expected).abs() < 1e-9, "DB S{}{}", i + 1, j + 1);
        }
    }

    #[test]
    fn larger_matrices_are_written_row_by_row_four_entries_a_line() {
        for n in [3, 5] {
            let values: Vec<Complex> = (0..n * n)
                .map(|k| Complex::new(k as f64, -(k as f64)))
                .collect();
            let text = file(
                NetworkParameters::S,
                TouchstoneFormat::Ri,
                TouchstoneVersion::One,
                &values,
                &vec![50.0; n],
            );
            let lines = data(&text);
            let per_row = n.div_ceil(4);
            assert_eq!(lines.len(), n * per_row, "{n} ports");
            assert_eq!(lines[0][0], 1.5);
            let numbers: Vec<f64> = lines
                .iter()
                .enumerate()
                .flat_map(|(index, line)| line[usize::from(index == 0)..].to_vec())
                .collect();
            let expected: Vec<f64> = values.iter().flat_map(|v| [v.re, v.im]).collect();
            assert_eq!(numbers, expected);
            assert!(lines.iter().all(|line| line.len() <= 9));
        }
    }

    #[test]
    fn version_2_names_a_reference_per_port_and_keeps_z_in_ohms() {
        let s = two_port();
        let text = file(
            NetworkParameters::S,
            TouchstoneFormat::Ri,
            TouchstoneVersion::Two,
            &s,
            &[50.0, 75.0],
        );
        let keywords: Vec<&str> = text.lines().filter(|l| !l.starts_with('!')).collect();
        assert_eq!(
            keywords[..8],
            [
                "[Version] 2.0",
                "# GHz S RI",
                "[Number of Ports] 2",
                "[Two-Port Data Order] 21_12",
                "[Number of Frequencies] 1",
                "[Reference] 50 75",
                "[Matrix Format] Full",
                "[Network Data]",
            ]
        );
        assert_eq!(keywords.last(), Some(&"[End]"));

        let z = [Complex::new(200.0, 10.0)];
        let two = file(
            NetworkParameters::Z,
            TouchstoneFormat::Ri,
            TouchstoneVersion::Two,
            &z,
            &[50.0],
        );
        assert!(!two.contains("[Reference]"));
        assert_eq!(data(&two), [vec![1.5, 200.0, 10.0]]);
        let one = file(
            NetworkParameters::Z,
            TouchstoneFormat::Ri,
            TouchstoneVersion::One,
            &z,
            &[50.0],
        );
        assert!(one.contains("# GHz Z RI R 50"));
        assert_eq!(data(&one), [vec![1.5, 4.0, 0.2]]);
        let y = file(
            NetworkParameters::Y,
            TouchstoneFormat::Ri,
            TouchstoneVersion::One,
            &[Complex::new(0.01, 0.0)],
            &[50.0],
        );
        assert_eq!(data(&y), [vec![1.5, 0.5, 0.0]]);
    }

    #[test]
    fn extensions_follow_the_version() {
        let extension = |version, parameters, n: usize| {
            let references = vec![50.0; n];
            Touchstone {
                parameters,
                format: TouchstoneFormat::Ma,
                version,
                unit: FrequencyUnit::Hertz,
                frequencies: &[],
                values: &[],
                references: &references,
                comments: &[],
            }
            .extension()
        };
        assert_eq!(
            extension(TouchstoneVersion::One, NetworkParameters::S, 2),
            "s2p"
        );
        assert_eq!(
            extension(TouchstoneVersion::One, NetworkParameters::Y, 4),
            "y4p"
        );
        assert_eq!(
            extension(TouchstoneVersion::Two, NetworkParameters::Z, 3),
            "ts"
        );
    }

    #[test]
    fn numbers_keep_ten_significant_digits() {
        assert_eq!(number(1.5), "1.5");
        assert_eq!(number(0.1 + 0.2), "0.3");
        assert_eq!(number(1.0 / 3.0), "0.3333333333");
        assert_eq!(number(1e-12), "1e-12");
        assert_eq!(number(f64::NAN), "NaN");
    }

    #[test]
    fn mdif_holds_a_block_per_point_after_its_values() {
        let values = two_port();
        let network = |references: &'static [f64]| Touchstone {
            parameters: NetworkParameters::S,
            format: TouchstoneFormat::Ri,
            version: TouchstoneVersion::One,
            unit: FrequencyUnit::Gigahertz,
            frequencies: &[1.5e9],
            values: &values,
            references,
            comments: &[],
        };
        let comments = ["Odezva".to_owned()];
        let text = Mdif {
            comments: &comments,
            blocks: vec![
                (
                    vec![
                        ("L".into(), VarValue::Number(65.0)),
                        ("name".into(), VarValue::Text("a \"b\"".into())),
                    ],
                    network(&[50.0, 50.0]),
                ),
                (
                    vec![("L".into(), VarValue::Number(70.5))],
                    network(&[75.0, 75.0]),
                ),
            ],
        }
        .write();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[..9],
            [
                "! Odezva",
                "",
                "VAR L = 65",
                "VAR name = \"a 'b'\"",
                "BEGIN ACDATA",
                "# GHz S RI R 50",
                "% F n11x n11y n21x n21y n12x n12y n22x n22y",
                "1.5 0.1 -0.2 -0.5 0.6 0.3 0.4 0 -0.7",
                "END",
            ]
        );
        assert_eq!(
            lines[10..13],
            ["VAR L = 70.5", "BEGIN ACDATA", "# GHz S RI R 75"]
        );
    }

    #[test]
    fn an_mdif_block_gives_each_matrix_row_a_line() {
        let values: Vec<Complex> = (0..9).map(|k| Complex::new(k as f64, 0.0)).collect();
        let network = Touchstone {
            parameters: NetworkParameters::S,
            format: TouchstoneFormat::Ri,
            version: TouchstoneVersion::One,
            unit: FrequencyUnit::Gigahertz,
            frequencies: &[2e9],
            values: &values,
            references: &[50.0; 3],
            comments: &[],
        };
        let mut file = String::new();
        network.mdif_block(&mut file);
        let lines: Vec<&str> = file.lines().collect();
        assert_eq!(
            lines[2..8],
            [
                "% F n11x n11y n12x n12y n13x n13y",
                "% n21x n21y n22x n22y n23x n23y",
                "% n31x n31y n32x n32y n33x n33y",
                "2 0 0 1 0 2 0",
                "3 0 4 0 5 0",
                "6 0 7 0 8 0",
            ]
        );
    }
}
