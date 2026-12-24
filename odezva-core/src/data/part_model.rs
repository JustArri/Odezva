//! Part models: networks makers measured, kept by part number, and the one
//! impedance each gives an element between a part's two pads. See
//! `book/src/design/board-part-models.md`.

use crate::{
    data::touchstone_block::{BlockParameter, MAX_PORTS, TouchstoneBlock},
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

/// A part number's model: the network its maker measured, or a SPICE
/// diode model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartModel {
    /// The file it came from, for people.
    pub file_name: String,
    #[serde(flatten)]
    pub data: PartData,
    /// A network's pad for each of its ports, in the file's order, for a
    /// part of more than two pads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pads: Vec<String>,
    /// The pad every port is measured against; without, the part's pad on
    /// a net whose name holds `GND`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// The name of the state `file_name` holds, when the model has named
    /// states: its first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    /// Its further named states, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<PartState>,
}

/// A part model's named state: a network of the same ports as its first.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartState {
    pub name: String,
    pub file_name: String,
    #[serde(flatten)]
    pub data: PartData,
}

impl PartModel {
    /// A model of one file, without pads or states.
    pub fn plain(file_name: String, data: PartData) -> Self {
        Self {
            file_name,
            data,
            pads: Vec::new(),
            reference: None,
            state: None,
            states: Vec::new(),
        }
    }

    /// Its states' names, in order; none for a model of one file.
    pub fn state_names(&self) -> Vec<&str> {
        self.state
            .iter()
            .map(String::as_str)
            .chain(self.states.iter().map(|state| state.name.as_str()))
            .collect()
    }

    /// The file and data of state `name`, or of its first when it has no
    /// such state, and whether it fell back so.
    pub fn pick(&self, name: Option<&str>) -> (&str, &PartData, bool) {
        if let Some(name) = name {
            if self.state.as_deref() == Some(name) {
                return (&self.file_name, &self.data, false);
            }
            if let Some(state) = self.states.iter().find(|state| state.name == name) {
                return (&state.file_name, &state.data, false);
            }
        }
        (&self.file_name, &self.data, self.state.is_some())
    }

    /// A network's ports; `None` for a SPICE model.
    pub fn ports(&self) -> Option<usize> {
        match &self.data {
            PartData::Network(network) => Some(network.ports),
            PartData::Diode(_) => None,
        }
    }

    /// Why the model doesn't hold together: its states, pads and reference.
    pub fn check(&self) -> Result<(), String> {
        let ports = self.ports();
        let names = self.state_names();
        for (k, name) in names.iter().enumerate() {
            if name.trim().is_empty() {
                return Err("a state's name is not empty".into());
            }
            if names[..k].contains(name) {
                return Err(format!("state '{name}' is named twice"));
            }
        }
        for state in &self.states {
            match &state.data {
                PartData::Network(network) if Some(network.ports) == ports => {}
                PartData::Network(network) => {
                    return Err(format!(
                        "state '{}' has {} ports, and the model's first state {}",
                        state.name,
                        network.ports,
                        ports.map_or("is a SPICE model".to_owned(), |n| format!("{n}"))
                    ));
                }
                PartData::Diode(_) => {
                    return Err(format!(
                        "state '{}' is a SPICE model; states are Touchstone files",
                        state.name
                    ));
                }
            }
        }
        if !self.states.is_empty() && ports.is_none() {
            return Err("a SPICE model has no states".into());
        }
        if self.pads.is_empty() {
            return match &self.reference {
                Some(_) => Err("a reference pad goes with the pads of the ports".into()),
                None => Ok(()),
            };
        }
        let Some(ports) = ports.filter(|&ports| ports >= 2) else {
            return Err("only a network of two ports or more takes pads".into());
        };
        if self.pads.len() != ports {
            return Err(format!(
                "it has {ports} ports, so it takes {ports} pads, not {}",
                self.pads.len()
            ));
        }
        for (k, pad) in self.pads.iter().enumerate() {
            if pad.trim().is_empty() {
                return Err("a pad is not empty".into());
            }
            if self.pads[..k].contains(pad) {
                return Err(format!("pad '{pad}' is given twice"));
            }
        }
        if let Some(reference) = &self.reference
            && self.pads.contains(reference)
        {
            return Err(format!(
                "pad '{reference}' is a port's, so it can't be the reference too"
            ));
        }
        Ok(())
    }
}

/// What a part model holds.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartData {
    Network(Network),
    Diode(SpiceDiode),
}

/// A SPICE level-1 diode model, as a `.model <name> D(…)` gives it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpiceDiode {
    /// The model's name in its file.
    pub name: String,
    /// Its values by the diode element's field names, in SI:
    /// `saturation_current`, `series_resistance`, ….
    pub parameters: BTreeMap<String, f64>,
    /// The SPICE parameters it gives that the diode element doesn't model,
    /// as `eg`, `xti`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dropped: Vec<String>,
}

/// A project's part models, by part number.
pub type PartModels = BTreeMap<String, PartModel>;

/// A part model to keep: a Touchstone file's or a SPICE model's text,
/// which the server reads, and for a part of more than two pads the pad of
/// each port and the reference pad.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartModelInput {
    pub file_name: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pads: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// Changes to a part model's pads; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PartModelPatch {
    pub pads: Option<Vec<String>>,
    /// A pad sets the reference, `null` removes it.
    #[serde(default, deserialize_with = "crate::data::node::some_or_null")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<String>))]
    pub reference: Option<Option<String>>,
}

/// A named state's file: a Touchstone file's text.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartStateInput {
    pub file_name: String,
    pub content: String,
}

/// A named state as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartStateInfo {
    pub name: String,
    pub file_name: String,
    /// Hz: its first and last frequency.
    pub band: [f64; 2],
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
    /// A network's ports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<usize>,
    /// Hz: a network's first and last frequency.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<[f64; 2]>,
    /// A SPICE diode model's parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diode: Option<SpiceDiode>,
    /// How it was measured; absent when it can't be used, as `problem`
    /// says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<Measured>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// The pad of each port, for a part of more than two pads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pads: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    /// Its named states, in order: the first is `file_name`'s.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<PartStateInfo>,
    /// The elements that name it.
    pub elements: Vec<String>,
}

/// SPICE's level-1 diode parameters, lower case, and the diode element's
/// fields they are.
pub const SPICE_DIODE_PARAMETERS: [(&str, &str); 11] = [
    ("is", "saturation_current"),
    ("n", "emission_coefficient"),
    ("rs", "series_resistance"),
    ("cjo", "junction_capacitance"),
    ("cj0", "junction_capacitance"),
    ("vj", "junction_potential"),
    ("m", "grading_coefficient"),
    ("fc", "depletion_coefficient"),
    ("tt", "transit_time"),
    ("bv", "breakdown_voltage"),
    ("ibv", "breakdown_current"),
];

/// A SPICE number: `1.5`, `2e-9`, `0.14p`, `10meg`, letters after a
/// suffix (`0.14pF`) ignored, case ignored.
pub fn spice_number(text: &str) -> Option<f64> {
    let text = text.trim().to_ascii_lowercase();
    // The longest start that is a number.
    let end = (1..=text.len())
        .rev()
        .filter(|&end| text.is_char_boundary(end))
        .find(|&end| {
            text[..end].starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '+' | '-'))
                && text[..end].parse::<f64>().is_ok()
        })?;
    let number: f64 = text[..end].parse().ok()?;
    let rest = &text[end..];
    let scale = if rest.starts_with("meg") {
        1e6
    } else if rest.starts_with("mil") {
        25.4e-6
    } else {
        match rest.chars().next() {
            None => 1.0,
            Some('t') => 1e12,
            Some('g') => 1e9,
            Some('k') => 1e3,
            Some('m') => 1e-3,
            Some('u' | 'µ') => 1e-6,
            Some('n') => 1e-9,
            Some('p') => 1e-12,
            Some('f') => 1e-15,
            Some(c) if c.is_ascii_alphabetic() => 1.0,
            Some(_) => return None,
        }
    };
    Some(number * scale)
}

/// A diode's parameters from SPICE's `name=value` pairs: by the element's
/// field names, in SI; the names it doesn't model; and the pairs whose
/// value doesn't read.
pub fn spice_diode_parameters<'a>(
    pairs: impl Iterator<Item = (&'a str, &'a str)>,
) -> (BTreeMap<String, f64>, Vec<String>, Vec<String>) {
    let mut parameters = BTreeMap::new();
    let mut dropped = Vec::new();
    let mut unread = Vec::new();
    for (name, value) in pairs {
        let name = name.trim().to_ascii_lowercase();
        let Some(&(_, field)) = SPICE_DIODE_PARAMETERS
            .iter()
            .find(|(spice, _)| *spice == name)
        else {
            if !dropped.contains(&name) {
                dropped.push(name);
            }
            continue;
        };
        match spice_number(value) {
            Some(number) => {
                parameters.insert(field.to_owned(), number);
            }
            None => unread.push(format!("{name}={value}")),
        }
    }
    (parameters, dropped, unread)
}

/// The `name=value` pairs of SPICE text: `is=1e-9 rs = 2`, commas and
/// brackets as spaces.
pub fn spice_pairs(text: &str) -> Vec<(String, String)> {
    let cleaned: String = text
        .chars()
        .map(|c| if matches!(c, ',' | '(' | ')') { ' ' } else { c })
        .collect();
    // `rs = 2` as `rs=2`.
    let joined = cleaned
        .split('=')
        .map(str::trim)
        .collect::<Vec<_>>()
        .join("=");
    joined
        .split_whitespace()
        .filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((name.to_owned(), value.to_owned()))
        })
        .collect()
}

/// Reads the SPICE diode model for part number `number` from a library's
/// text: `.model <name> D(…)` lines, `+` continuing a line, `*` starting
/// a comment line and `;` a comment. The one named `number` (case
/// ignored), else the only one.
pub fn read_spice_diode(text: &str, number: &str) -> Result<SpiceDiode, String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        match (line.strip_prefix('+'), lines.last_mut()) {
            (Some(rest), Some(last)) => {
                last.push(' ');
                last.push_str(rest);
            }
            _ => lines.push(line.to_owned()),
        }
    }
    let mut models = Vec::new();
    for line in &lines {
        let mut words = line.splitn(3, char::is_whitespace);
        if !words
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case(".model"))
        {
            continue;
        }
        let (Some(name), Some(rest)) = (words.next(), words.next()) else {
            continue;
        };
        let rest = rest.trim_start();
        let kind: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
        if kind.eq_ignore_ascii_case("d") {
            models.push((name.to_owned(), rest[kind.len()..].to_owned()));
        }
    }
    let (name, body) = match models.len() {
        0 => return Err("it has no `.model <name> D(…)` line".into()),
        1 => models.remove(0),
        _ => models
            .into_iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(number))
            .ok_or_else(|| format!("it has several diode models and none is named '{number}'"))?,
    };
    let pairs = spice_pairs(&body);
    let (parameters, dropped, unread) =
        spice_diode_parameters(pairs.iter().map(|(n, v)| (n.as_str(), v.as_str())));
    if let Some(bad) = unread.first() {
        return Err(format!("model '{name}': '{bad}' doesn't read"));
    }
    Ok(SpiceDiode {
        name,
        parameters,
        dropped,
    })
}

/// Reads a Touchstone file of 1 to 8 ports, version 1 (`.s1p`, `.s2p`, …)
/// or 2.0: the option line `# <unit> <S|Y|Z> <MA|DB|RI> R <Ω>`, its
/// defaults GHz, S, MA and 50 Ω, then a frequency and the matrix per
/// point, row by row. `!` starts a comment. Version 1 Z and Y are
/// normalized by R, and its two-ports come as 11, 21, 12, 22; version 2.0
/// gives Z and Y in Ω and S, and its order as `[Two-Port Data Order]`. A
/// version 1 file says its ports by `file_name`'s extension, `.s3p`; one
/// named otherwise is read as one or two ports by its numbers.
pub fn read_touchstone(text: &str, file_name: &str) -> Result<Network, String> {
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
    let ports = match ports.or_else(|| ports_by_name(file_name)) {
        Some(ports) => ports,
        None if !numbers.len().is_multiple_of(9) => 1,
        None => one_or_two(&numbers),
    };
    if !(1..=MAX_PORTS).contains(&ports) {
        return Err(format!(
            "the file has {ports} ports; a part model has 1 to {MAX_PORTS}"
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

/// The ports a version 1 file's extension gives: 3 for `.s3p`, `.y3p` or
/// `.z3p`.
fn ports_by_name(file_name: &str) -> Option<usize> {
    let extension = file_name.rsplit_once('.')?.1.to_ascii_lowercase();
    let digits = extension.strip_prefix(['s', 'y', 'z'])?.strip_suffix('p')?;
    digits.parse().ok()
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
            ports: 1,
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
        if self.ports > 2 {
            return Err(format!(
                "it has {} ports; a part of two pads takes one or two",
                self.ports
            ));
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

impl Network {
    /// The network as a block of all its ports, in the file's order.
    pub fn block(&self) -> TouchstoneBlock {
        TouchstoneBlock {
            parameter: self.parameter,
            reference_impedance: self.reference_impedance,
            ports: self.ports,
            frequencies: self.frequencies.clone(),
            values: self.values.concat(),
            max_order: 10,
            error_limit: 0.01,
            source: None,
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
            let network = read_touchstone(&two_port(&z, shunt), "part.s2p").unwrap();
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
    fn spice_diode_models_read_with_their_suffixes_and_continuations() {
        assert_eq!(spice_number("0.14pF"), Some(0.14e-12));
        assert_eq!(spice_number("10meg"), Some(10e6));
        assert_eq!(spice_number("1.1E-7"), Some(1.1e-7));
        assert_eq!(spice_number("2m"), Some(2e-3));
        assert_eq!(spice_number("x"), None);
        let library = "* two diodes\n.model OTHER D(IS=1n)\n\
                       .MODEL BAT15-03W D(IS=1.1e-7 N=1.05 RS = 2.5 ; series\n\
                       + CJO=0.26p XTI=2 EG=0.69)\n";
        let diode = read_spice_diode(library, "bat15-03w").unwrap();
        assert_eq!(diode.name, "BAT15-03W");
        assert_eq!(diode.parameters["saturation_current"], 1.1e-7);
        assert_eq!(diode.parameters["series_resistance"], 2.5);
        assert_eq!(diode.parameters["junction_capacitance"], 0.26e-12);
        assert_eq!(diode.dropped, vec!["xti".to_owned(), "eg".to_owned()]);
        assert!(
            read_spice_diode(library, "nope")
                .unwrap_err()
                .contains("several")
        );
        assert!(read_spice_diode(".model Q1 NPN(BF=100)", "Q1").is_err());
    }

    #[test]
    fn files_read_in_their_versions_and_odd_two_ports_are_refused() {
        let one = read_touchstone("# MHz Z MA R 50\n100 1 90\n200 2 90\n", "a.z1p").unwrap();
        assert_eq!(one.ports, 1);
        // Version 1 Z normalized: 50 Ω times j1.
        assert!((one.values[0][0] - Complex::new(0.0, 50.0)).abs() < 1e-9);
        let two = read_touchstone(
            "[Version] 2.0\n# GHz S RI R 50\n[Number of Ports] 2\n\
             [Two-Port Data Order] 12_21\n[Number of Frequencies] 2\n[Network Data]\n\
             1 0.1 0 0.2 0 0.3 0 0.4 0\n2 0.1 0 0.2 0 0.3 0 0.4 0\n[End]\n",
            "b.ts",
        )
        .unwrap();
        assert_eq!(two.values[0][1], Complex::new(0.2, 0.0));
        let (_, measured) = read_touchstone(&two_port(capacitor(1e-12, 0.0), false), "c.s2p")
            .unwrap()
            .element_block()
            .unwrap();
        assert_eq!(measured, Measured::Series);
        // An amplifier's two-port is no part.
        let amplifier = "# GHz S RI R 50\n1 0.1 0 0.01 0 3 0 0.2 0\n2 0.1 0 0.01 0 3 0 0.2 0\n";
        let refused = read_touchstone(amplifier, "amp.s2p")
            .unwrap()
            .element_block();
        assert!(refused.unwrap_err().contains("neither"));
        assert!(
            read_touchstone("# GHz H MA\n", "h.s2p")
                .unwrap_err()
                .contains("H parameters")
        );
    }

    #[test]
    fn a_version_one_three_port_reads_its_ports_by_name_row_by_row() {
        // Rows wrap after four pairs, each row on its own line.
        let text = "# GHz S RI R 50\n\
                    1 0.1 0 0.2 0 0.3 0\n  0.2 0 0.1 0 0.4 0\n  0.3 0 0.4 0 0.1 0\n\
                    2 0.1 0 0.2 0 0.3 0\n  0.2 0 0.1 0 0.4 0\n  0.3 0 0.4 0 0.1 0\n";
        let network = read_touchstone(text, "LFB182G45.S3P").unwrap();
        assert_eq!(network.ports, 3);
        assert_eq!(network.values[0][5], Complex::new(0.4, 0.0));
        assert_eq!(network.block().values.len(), 18);
        assert!(network.element_block().unwrap_err().contains("3 ports"));
        assert!(
            read_touchstone(text, "x.s9p")
                .unwrap_err()
                .contains("1 to 8")
        );
    }
}
