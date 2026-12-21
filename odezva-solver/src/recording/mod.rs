//! Recording outputs, shared by every solver: see
//! `book/src/design/recording.md`.
//!
//! A solver says where it can be sampled ([`Mesh`]) and what its fields are
//! now ([`Fields`]); the recording decides what to ask for and when, and
//! makes results of the answers: probe signals and spectra, field monitors,
//! S-matrices and energy balances.
//!
//! Every spectrum is divided by the excitation signal's, so results are the
//! steady state for the signal replaced by `cos(2πft)`, amplitude kept, with
//! `x(t) = Re(X e^{jωt})`. A frequency-domain solver drives each frequency
//! that way and needs no division.

mod balance;
mod extrapolation;
mod far;
mod outputs;
pub mod spectral;
#[cfg(test)]
mod tests;
mod waves;

use crate::{
    data::{
        capability::DiagnosticSpec,
        domain::{Dimension, Face},
        element::ElementId,
        excitation::{ExcitationCopy, ExcitationId, ExcitationKind, Terminal},
        geometry::{Point, Region},
        material::MaterialId,
        model::Model,
        output::{Conversion, OutputKind, Sampling},
    },
    expressions::engine::ExpressionValue,
    jobs::{
        resonances::Modes,
        results::{
            Array, ArrayData, Complex, ConversionData, DiagnosticResult, Grid, OutputResult,
        },
        solver::SolverInput,
    },
};
use balance::{Books, FrequencyBalance, TimeBalance};
pub use extrapolation::CHECK_PERIODS;
pub use far::{FarPowers, Huygens, HuygensTerm, Mirror};
pub use outputs::Needs;
use outputs::{FrequencyOutput, TimeOutput};
use std::collections::HashMap;
pub use waves::{
    Drive, EXCITATION, PORT_SIGNALS, PortWaves, energy_array, port_results, tdr_array, wave_unit,
};
use waves::{FrequencyWaves, TimeWaves};

/// A tap's number, where its values are, and for a voltage or current
/// each edge's dl, m (else empty).
type Tapped = (usize, Grid<Array>, Vec<[f64; 3]>);

/// Where an output asks for values, in meters.
#[derive(Debug, Clone, PartialEq)]
pub enum Placement {
    /// A probe's position.
    Point(Point<f64>),
    /// A monitor's region; `None` is the whole domain.
    Region(Option<Region<f64>>),
    /// Conductors' surfaces within a region (`None`: all of them), for
    /// surface current and charge: the solver's mesh of them as a
    /// [`Grid::Surface`], each cell sampled just outside its conductor,
    /// along its normal.
    Surface(Option<Region<f64>>),
}

/// What a voltage or current output sums over, in meters.
#[derive(Debug, Clone, PartialEq)]
pub enum Integral {
    /// E along the grid's edges from `position` to `end`, along x, then y,
    /// then z.
    Path {
        position: Point<f64>,
        end: Point<f64>,
    },
    /// H along the dual edges around a rectangle, counterclockwise seen
    /// from the positive side of the axis it is flat in (y in 2D).
    Loop(Region<f64>),
}

/// Edges' midpoints, m, as the grid [`Mesh::edges`] gives.
pub fn edge_grid(midpoints: &[[f64; 3]]) -> Grid<Array> {
    Grid::Points {
        positions: Array::new(
            vec![midpoints.len(), 3],
            "m",
            ArrayData::Real(midpoints.iter().flatten().copied().collect()),
        ),
    }
}

/// Where mesh lines must lie for voltage paths: every path's two ends.
pub fn path_ends(model: &Model) -> Vec<Point<f64>> {
    let constant = |value: &ExpressionValue| value.constant().unwrap_or_default();
    let point = |point: &Point<ExpressionValue>| Point {
        anchor: None,
        x: point.x.as_ref().map(constant),
        y: point.y.as_ref().map(constant),
        z: point.z.as_ref().map(constant),
    };
    model
        .outputs
        .iter()
        .filter_map(|output| match &output.kind {
            OutputKind::Voltage { position, end, .. } => Some([point(position), point(end)]),
            _ => None,
        })
        .flatten()
        .chain(
            model
                .excitations
                .iter()
                .filter(|excitation| {
                    matches!(excitation.kind, ExcitationKind::WaveguidePort { .. })
                })
                .flat_map(|excitation| excitation.kind.modes())
                .filter_map(|mode| mode.line().0)
                .flat_map(|voltage| [point(&voltage.position), point(&voltage.end)]),
        )
        .collect()
}

/// Where a port's waves are referred to, as the phase a wave gains on its
/// way there from the port: negative for a plane inside the domain.
#[derive(Debug, Clone, PartialEq)]
pub enum ReferencePlane {
    /// Along a line without dispersion: the time a wave takes, s.
    Delay(f64),
    /// Along a dispersive line: `(frequency, phase)` in Hz and rad, at
    /// rising frequencies; linear between and beyond them.
    Phases(Vec<(f64, f64)>),
}

impl ReferencePlane {
    /// The phase at `frequency`, rad.
    pub fn phase(&self, frequency: f64) -> f64 {
        match self {
            ReferencePlane::Delay(delay) => 2.0 * std::f64::consts::PI * frequency * delay,
            ReferencePlane::Phases(table) => match table.as_slice() {
                [] => 0.0,
                [(_, phase)] => *phase,
                _ => {
                    let at = table
                        .windows(2)
                        .position(|pair| frequency <= pair[1].0)
                        .unwrap_or(table.len() - 2);
                    let ((f0, p0), (f1, p1)) = (table[at], table[at + 1]);
                    p0 + (p1 - p0) * (frequency - f0) / (f1 - f0)
                }
            },
        }
    }

    /// The factor that takes an outgoing wave from the port to the plane,
    /// e^{−jφ}; its inverse takes an incident one.
    pub fn shift(&self, frequency: f64) -> Complex {
        Complex::cis(-self.phase(frequency))
    }
}

/// Where a power wave leaves the domain.
#[derive(Debug, Clone, PartialEq)]
pub enum ExitKind {
    /// A port mode, with the impedance its S-parameters are referred to, Ω,
    /// and its reference plane.
    Port {
        terminal: Terminal,
        reference_impedance: f64,
        reference: ReferencePlane,
    },
    /// An open face without a port, where power radiates away.
    Face(Face),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Exit {
    pub kind: ExitKind,
    /// The wave impedance where the wave is taken, Ω.
    pub eta: f64,
    /// For a port whose mode changes with frequency, the frequencies (Hz)
    /// at which the solver measures its waves each step with the mode as
    /// it is there ([`Fields::basis_waves`]); the waves at any frequency
    /// interpolate them. Empty: [`Fields::waves`] alone, and the incident
    /// wave as the drive sets it.
    pub basis: Vec<f64>,
    /// Per frequency of the plan, what the interpolated overlaps on E and
    /// on H are multiplied by; empty for 1.
    pub scales: Vec<(f64, f64)>,
    /// For a port mode whose phase runs across its face, its mode
    /// frequency, Hz: its basis overlaps come four per field, the incoming
    /// wave's real and imaginary parts, then the outgoing one's, and its
    /// wave each step lacks the part [`Fields::quadrature_waves`] gives,
    /// read a quarter period late there.
    pub phased: Option<f64>,
    /// Hz: below it the port's mode does not propagate and its
    /// S-parameters are 0; 0 for none.
    pub cutoff: f64,
    /// A waveguide port mode's line impedance, from its voltage path or
    /// current loop; `None` without one, its waves then referred to `eta`.
    pub line: Option<LineImpedance>,
}

/// A port mode's line impedance, which its waves of unit power are power
/// waves against.
#[derive(Debug, Clone, PartialEq)]
pub struct LineImpedance {
    /// Ω per frequency of the plan; NaN where it is unknown: below cutoff,
    /// or where the path or loop misses the mode.
    pub spectrum: Vec<f64>,
    /// Ω at the mode frequency, which time signals are referred to.
    pub at_mode: f64,
    /// Whether the reference impedance is the line's own, at each
    /// frequency, rather than one the port gives.
    pub follows: bool,
}

impl Exit {
    fn reference_impedance(&self) -> f64 {
        match &self.kind {
            ExitKind::Port {
                reference_impedance,
                ..
            } => *reference_impedance,
            ExitKind::Face(_) => self.eta,
        }
    }

    /// At the plan's frequency `k`, the impedance its measured waves are
    /// power waves against and the one its results are referred to. Where
    /// its line impedance is unknown, both are 1: the waves stay the mode's.
    pub fn impedances(&self, k: usize) -> (f64, f64) {
        let reference = self.reference_impedance();
        let Some(line) = &self.line else {
            return (self.eta, reference);
        };
        match line.spectrum.get(k).copied().filter(|z| z.is_finite()) {
            Some(z) => (z, if line.follows { z } else { reference }),
            None => (1.0, 1.0),
        }
    }

    /// The reference impedance at the plan's frequency `k`, as results
    /// report it.
    pub fn reference_at(&self, k: usize) -> f64 {
        match &self.line {
            Some(line) if line.follows => line
                .spectrum
                .get(k)
                .copied()
                .filter(|z| z.is_finite())
                .unwrap_or(line.at_mode),
            _ => self.reference_impedance(),
        }
    }

    /// For time signals, the impedance its waves are power waves against
    /// and the one they are referred to: the line's at the mode frequency.
    pub fn time_impedances(&self) -> (f64, f64) {
        let reference = self.reference_impedance();
        match &self.line {
            None => (self.eta, reference),
            Some(line) => (
                line.at_mode,
                if line.follows {
                    line.at_mode
                } else {
                    reference
                },
            ),
        }
    }
}

/// Where an energy balance measures the power leaving the domain where
/// leaving is not one wave: part of a closed line (a surface in 3D) just
/// inside the open faces, outside every total-field region, so its fields
/// are scattered ones. Each term is one product of an E and an H component
/// at a point, and the power through it is `weight · e · h`, its sign and
/// length (area) included.
#[derive(Debug, Clone, PartialEq)]
pub struct FluxLine {
    pub owner: FluxOwner,
    pub weights: Vec<f64>,
}

/// What a flux line's power belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FluxOwner {
    /// An open face, the stretches ports take excepted.
    Face(Face),
    /// A port's stretch of the faces: what leaves it in modes it does not
    /// list.
    Port(ExcitationCopy),
    /// A line across a port inside its launch, counted inward: with what
    /// leaves through the port, the power its launch puts in when it drives
    /// the run.
    Launch(ExcitationCopy),
}

/// A scalar where a material takes energy from the field: one component of
/// E at a point (electric) or of H (magnetic), standing for `volume` of the
/// domain (m in 1D, m² in 2D, m³ in 3D). For a lumped element, `element`
/// names it, `shares` is empty, and the field and current are its voltage
/// and current (a sheet's E and surface current in 1D), possibly both
/// delayed alike.
#[derive(Debug, Clone, PartialEq)]
pub struct Lossy {
    pub magnetic: bool,
    pub volume: f64,
    /// The materials its loss belongs to, with their shares, summing to 1.
    pub shares: Vec<(MaterialId, f64)>,
    /// Whether it carries a conduction current (σE or σ_m H).
    pub conduction: bool,
    /// Whether it has a dispersive polarization.
    pub dispersive: bool,
    /// The lumped element it is, if one.
    pub element: Option<ElementId>,
    /// Whether the solver's books count its energy, as they do an
    /// element's or a lossy metal surface's; else the recording sums its
    /// work over time.
    pub booked: bool,
}

/// What a solver's mesh offers the recording. Asked once per job, after
/// meshing.
pub trait Mesh {
    /// Plans sampling at `placement` and says where the values will be: one
    /// point for a probe; for a region the solver's points inside it, or
    /// the one nearest it. Taps are numbered in the order they are planned,
    /// from 0.
    fn tap(&mut self, placement: &Placement) -> Result<Grid<Array>, String>;

    /// Plans sampling the edges `integral` sums over, numbered with the
    /// taps: their midpoints as [`Grid::Points`], each reading only its own
    /// component, and each edge's vector dl, m, so that the integral is
    /// Σ field · dl.
    fn edges(&mut self, integral: &Integral) -> Result<(Grid<Array>, Vec<[f64; 3]>), String> {
        let _ = integral;
        Err("this solver records no voltages or currents".into())
    }

    /// Every port mode, and every open face without a port.
    fn exits(&self) -> Vec<Exit>;

    /// Where materials can take energy from the field; asked only for an
    /// energy balance.
    fn lossy(&mut self) -> Vec<Lossy>;

    /// Where an energy balance measures what leaves through open faces and
    /// ports by its flux, in [`Fields::fluxes`]' order; asked only for an
    /// energy balance. Empty where every exit is one wave, as in 1D.
    fn fluxes(&mut self) -> Vec<FluxLine> {
        Vec::new()
    }

    /// The closed surface a far field is transformed from: just inside the
    /// open faces, or on `region`'s faces, in [`Fields::huygens`]' order.
    fn huygens(&mut self, _region: Option<&Region<f64>>) -> Result<Huygens, String> {
        Err("this solver gives no far fields".into())
    }
}

/// The fields, Cartesian in SI units, and the conductivities, at a tap's
/// points. D and P are at E's time, B and μ₀M at H's. A solver that does not
/// fill a quantity leaves it 0.
#[derive(Debug, Clone, Default)]
pub struct Frame<T> {
    pub e: Vec<[T; 3]>,
    pub h: Vec<[T; 3]>,
    /// D, C/m²: ε∞E and the polarization of dispersion terms.
    pub d: Vec<[T; 3]>,
    /// B, T.
    pub b: Vec<[T; 3]>,
    /// The polarization of dispersion terms, C/m².
    pub p: Vec<[T; 3]>,
    /// The magnetic polarization of dispersion terms, μ₀M, T.
    pub m: Vec<[T; 3]>,
    /// S/m.
    pub sigma: Vec<f64>,
    /// Ω/m.
    pub sigma_m: Vec<f64>,
    /// What its output takes: a solver may leave the rest unsampled.
    pub wants: Wants,
}

/// The parts of a [`Frame`] an output takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wants {
    /// E, D and P.
    pub electric: bool,
    /// H, B and μ₀M.
    pub magnetic: bool,
    /// σ and σ_m.
    pub conductivity: bool,
}

impl Wants {
    pub const ALL: Wants = Wants {
        electric: true,
        magnetic: true,
        conductivity: true,
    };
}

impl Default for Wants {
    fn default() -> Self {
        Wants::ALL
    }
}

impl<T: Copy + Default> Frame<T> {
    fn new(points: usize) -> Self {
        let zero = || vec![[T::default(); 3]; points];
        Self {
            wants: Wants::ALL,
            e: zero(),
            h: zero(),
            d: zero(),
            b: zero(),
            p: zero(),
            m: zero(),
            sigma: vec![0.0; points],
            sigma_m: vec![0.0; points],
        }
    }
}

/// At a [`Lossy`] scalar: the field (E or H), its conduction current density
/// (σE or σ_m H) and its polarization (P or the magnetic one, μ₀M), all at
/// the field's time.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Loss<T> {
    pub field: T,
    pub current: T,
    pub polarization: T,
}

/// What a solver's fields are now: real values at a time step in the time
/// domain, phasors at a frequency in the frequency domain.
pub trait Fields<T> {
    /// Fills `frame` at every point of tap `tap`.
    fn sample(&self, tap: usize, frame: &mut Frame<T>);

    /// The outgoing power wave at each exit, in the order of
    /// [`Mesh::exits`]: √W/m² in 1D, √W in 3D. The excited port's own
    /// incident wave is not part of it.
    fn waves(&self, outgoing: &mut [T]);

    /// At each lossy scalar, in the order of [`Mesh::lossy`].
    fn losses(&self, losses: &mut [Loss<T>]);

    /// At each term of every flux line, in [`Mesh::fluxes`]' order: the
    /// grid's E (at E's time) and H (at H's time), and the incident wave's
    /// E and H there at the same times, 0 where no wave enters through a
    /// total-field box.
    fn fluxes(&self, _e: &mut [T], _h: &mut [T], _incident_e: &mut [T], _incident_h: &mut [T]) {}

    /// At each exit with basis frequencies, in exit order, at each of
    /// them: E's overlap with the mode's H there (`electric`, at E's time)
    /// and the mode's E's overlap with H (`magnetic`, at H's time), scaled
    /// so that the incoming power wave is (electric + magnetic) / 2 and the
    /// outgoing one (electric − magnetic) / 2.
    fn basis_waves(&self, _electric: &mut [T], _magnetic: &mut [T]) {}

    /// At each exit, in exit order: a phased one's outgoing wave a quarter
    /// period ahead ([`Exit::phased`]); 0 at the others.
    fn quadrature_waves(&self, _values: &mut [T]) {}

    /// At each term of far-field surface `surface` (numbered as planned,
    /// from 0): the scattered field's tangential E (at E's time) and H (at
    /// H's time), the incident wave's taken off inside a total-field box.
    fn huygens(&self, _surface: usize, _e: &mut [T], _h: &mut [T]) {}

    /// The ideal source of the run's drive `drive`, if it is one: its
    /// voltage and the current it drives into the structure, per square in
    /// 1D (V/m and A/m). In the time domain the voltage is now and the
    /// current the mean over the step that ended now, half a step earlier,
    /// as E and H pair in a Yee scheme.
    fn source(&self, _drive: usize) -> Option<(T, T)> {
        None
    }
}

/// What a run brings in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Incident {
    /// A wave: its peak E for the signal's peak, V/m, entering where the
    /// wave impedance is `eta`, Ω.
    Wave { amplitude: f64, eta: f64 },
    /// An ideal source of peak `amplitude` in `unit` for the signal's
    /// peak. What it brings in is what [`Fields::source`] delivers.
    Source { amplitude: f64, unit: &'static str },
}

impl Incident {
    /// The peak value of what the run injects, and its unit.
    fn amplitude(self) -> (f64, &'static str) {
        match self {
            Incident::Wave { amplitude, .. } => (amplitude, "V/m"),
            Incident::Source { amplitude, unit } => (amplitude, unit),
        }
    }
}

/// The diagnostics the recording gives a time-domain solver.
pub fn diagnostics() -> Vec<DiagnosticSpec> {
    waves::specs()
}

/// The units of power and energy in `dimension`: per unit area in 1D, per
/// unit length along y in 2D, whole in 3D.
fn units(dimension: Dimension) -> (&'static str, &'static str) {
    match dimension {
        Dimension::One => ("W/m²", "J/m²"),
        Dimension::Two => ("W/m", "J/m"),
        Dimension::Three => ("W", "J"),
    }
}

/// What a whole job records: its taps, exits and frequencies. Build it once
/// after meshing, then open a run per terminal.
pub struct Plan<'a> {
    input: &'a SolverInput<'a>,
    /// Of spectra, S-parameters and energy balances, Hz.
    frequencies: Vec<f64>,
    /// Per model output, its tap if it has one, with the dl of each of its
    /// edges for a voltage or current.
    taps: Vec<Option<Tapped>>,
    exits: Vec<Exit>,
    lossy: Vec<Lossy>,
    fluxes: Vec<FluxLine>,
    /// Every how many of `frequencies` the energy balance is taken at.
    balance_stride: usize,
    /// The conversions of S-parameters, in the order of the outputs.
    conversions: Vec<Shifted>,
    /// Every how many steps the running transforms take a sample.
    every: usize,
    /// Per far-field output, in order, its surface.
    huygens: Vec<Huygens>,
}

/// A conversion's orders and the frequencies it transforms at: every input
/// frequency shifted by every order, order-major.
#[derive(Debug, Clone)]
pub(crate) struct Shifted {
    modulation: f64,
    orders: Vec<i32>,
    pub(crate) frequencies: Vec<f64>,
}

impl Shifted {
    fn new(conversion: &Conversion<ExpressionValue>, frequencies: &[f64]) -> Self {
        let modulation = conversion
            .modulation_frequency
            .constant()
            .unwrap_or_default();
        let orders: Vec<i32> = conversion.orders.all().collect();
        let frequencies = orders
            .iter()
            .flat_map(|&n| {
                frequencies
                    .iter()
                    .map(move |f| f + f64::from(n) * modulation)
            })
            .collect();
        Self {
            modulation,
            orders,
            frequencies,
        }
    }

    /// The conversion of `sums`, a transform at the shifted frequencies,
    /// by `signal`, the signal's at the input frequencies:
    /// `[orders, frequencies]`.
    fn divide(&self, sums: &[Complex], signal: &[Complex]) -> Vec<Complex> {
        let count = signal.len();
        sums.iter()
            .enumerate()
            .map(|(index, &sum)| sum / signal[index % count])
            .collect()
    }

    fn data(
        &self,
        frequencies: &[f64],
        unit: &str,
        shape: Vec<usize>,
        values: Vec<Complex>,
    ) -> ConversionData<Array> {
        ConversionData {
            modulation_frequency: self.modulation,
            orders: Array::real("", self.orders.iter().map(|&n| f64::from(n)).collect()),
            frequencies: Array::real("Hz", frequencies.to_vec()),
            values: Array::new(shape, unit, ArrayData::Complex(values)),
        }
    }
}

/// One S-matrix column: each port mode's outgoing wave over the
/// frequencies, for the excited one's unit incident wave, and the same at
/// the shifted frequencies of each S-parameter conversion.
#[derive(Debug, Clone, Default)]
pub struct Column {
    pub waves: HashMap<Terminal, Vec<Complex>>,
    pub conversions: Vec<HashMap<Terminal, Vec<Complex>>>,
}

/// What one run gives.
pub struct Run {
    pub outputs: Vec<OutputResult<Array>>,
    pub diagnostics: Vec<DiagnosticResult<Array>>,
    /// The S-matrix column, if the run excites a port mode.
    pub column: Option<(Terminal, Column)>,
    /// What the run left out or could not do, for the job's warnings.
    pub warnings: Vec<String>,
}

impl<'a> Plan<'a> {
    /// `frequencies` are those of spectra, S-parameters and energy
    /// balances, Hz.
    pub fn new(
        input: &'a SolverInput<'a>,
        mesh: &mut impl Mesh,
        frequencies: Vec<f64>,
    ) -> Result<Self, String> {
        let constant = |value: &ExpressionValue| value.constant().unwrap_or_default();
        let point = |point: &Point<ExpressionValue>| Point {
            anchor: None,
            x: point.x.as_ref().map(constant),
            y: point.y.as_ref().map(constant),
            z: point.z.as_ref().map(constant),
        };
        let mut taps = Vec::new();
        let mut count = 0;
        let mut balance = false;
        let mut huygens = Vec::new();
        let conversions = input
            .model
            .outputs
            .iter()
            .filter_map(|output| match &output.kind {
                OutputKind::SParameters {
                    conversion: Some(conversion),
                    ..
                } => Some(Shifted::new(conversion, &frequencies)),
                _ => None,
            })
            .collect();
        for output in &input.model.outputs {
            let placement = match &output.kind {
                OutputKind::FieldProbe { position, .. } => Placement::Point(point(position)),
                OutputKind::Voltage { position, end, .. } => {
                    let integral = Integral::Path {
                        position: point(position),
                        end: point(end),
                    };
                    let (grid, lengths) = mesh
                        .edges(&integral)
                        .map_err(|error| format!("voltage '{}': {error}", output.name))?;
                    taps.push(Some((count, grid, lengths)));
                    count += 1;
                    continue;
                }
                OutputKind::Current { region, .. } => {
                    let integral = Integral::Loop(Region {
                        min: point(&region.min),
                        max: point(&region.max),
                    });
                    let (grid, lengths) = mesh
                        .edges(&integral)
                        .map_err(|error| format!("current '{}': {error}", output.name))?;
                    taps.push(Some((count, grid, lengths)));
                    count += 1;
                    continue;
                }
                OutputKind::FieldMonitor { region, field, .. } => {
                    let region = region.as_ref().map(|region| Region {
                        min: point(&region.min),
                        max: point(&region.max),
                    });
                    match field.is_surface() {
                        true => Placement::Surface(region),
                        false => Placement::Region(region),
                    }
                }
                OutputKind::EnergyBalance {} => {
                    balance = true;
                    taps.push(None);
                    continue;
                }
                OutputKind::SParameters { .. } | OutputKind::PortSignals { .. } => {
                    taps.push(None);
                    continue;
                }
                OutputKind::FarField { region, .. } => {
                    let region = region.as_ref().map(|region| Region {
                        min: point(&region.min),
                        max: point(&region.max),
                    });
                    let surface = mesh
                        .huygens(region.as_ref())
                        .map_err(|error| format!("far field '{}': {error}", output.name))?;
                    huygens.push(surface);
                    taps.push(None);
                    continue;
                }
            };
            let grid = mesh.tap(&placement)?;
            taps.push(Some((count, grid, Vec::new())));
            count += 1;
        }
        Ok(Self {
            input,
            frequencies,
            taps,
            exits: mesh.exits(),
            lossy: if balance { mesh.lossy() } else { Vec::new() },
            fluxes: if balance { mesh.fluxes() } else { Vec::new() },
            balance_stride: 1,
            conversions,
            every: 1,
            huygens,
        })
    }

    /// The same plan with energy balances taken at no more than `points`
    /// of its frequencies, every k-th from the first.
    pub fn balance_points(mut self, points: usize) -> Self {
        self.balance_stride = self.frequencies.len().div_ceil(points.max(1)).max(1);
        self
    }

    /// The indices of the frequencies energy balances are taken at.
    fn balance_indices(&self) -> Vec<usize> {
        (0..self.frequencies.len())
            .step_by(self.balance_stride)
            .collect()
    }

    /// The flux terms `Fields::fluxes` fills.
    pub fn flux_terms(&self) -> usize {
        self.fluxes.iter().map(|line| line.weights.len()).sum()
    }

    /// The same plan with running transforms taking every `every`-th step.
    pub fn sampling_every(mut self, every: usize) -> Self {
        self.every = every.max(1);
        self
    }

    /// The highest frequency any running transform is taken at, Hz: of
    /// spectra, S-parameters and their conversions, absolute spectra over
    /// a band, and field monitors.
    pub fn top_frequency(&self) -> f64 {
        let constant = |value: &ExpressionValue| value.constant().unwrap_or_default();
        let mut top = self.frequencies.iter().copied().fold(0.0, f64::max);
        for shifted in &self.conversions {
            top = shifted.frequencies.iter().copied().fold(top, f64::max);
        }
        for output in &self.input.model.outputs {
            let found = match &output.kind {
                OutputKind::FieldProbe {
                    band, conversion, ..
                } => band
                    .as_ref()
                    .map(|band| constant(&band.end))
                    .into_iter()
                    .chain(conversion.as_ref().map(|conversion| {
                        Shifted::new(conversion, &self.frequencies)
                            .frequencies
                            .into_iter()
                            .fold(0.0, f64::max)
                    }))
                    .fold(0.0, f64::max),
                OutputKind::PortSignals {
                    band: Some(band), ..
                } => constant(&band.end),
                OutputKind::FieldMonitor {
                    at: Sampling::Frequency { frequency },
                    ..
                }
                | OutputKind::FarField { frequency, .. } => constant(frequency),
                _ => 0.0,
            };
            top = top.max(found.abs());
        }
        top
    }

    pub fn frequencies(&self) -> &[f64] {
        &self.frequencies
    }

    /// Every frequency a frequency-domain solver must solve at: the sweep's
    /// and each frequency monitor's, ascending.
    pub fn solve_frequencies(&self) -> Vec<f64> {
        let mut all = self.frequencies.clone();
        for output in &self.input.model.outputs {
            if let OutputKind::FieldMonitor {
                at: Sampling::Frequency { frequency },
                ..
            } = &output.kind
            {
                all.push(frequency.constant().unwrap_or_default());
            }
        }
        all.sort_by(f64::total_cmp);
        all.dedup();
        all
    }

    /// The scalars `Fields::losses` fills.
    pub fn lossy(&self) -> usize {
        self.lossy.len()
    }

    /// The exits `Fields::waves` fills.
    pub fn exits(&self) -> usize {
        self.exits.len()
    }

    /// For each time monitor, its name and what it will take at time step
    /// `dt`: how often, how many points, and how much memory.
    pub fn monitor_estimates(&self, dt: f64) -> Vec<(String, String)> {
        let unit = self.input.project.units().time;
        let shown = |seconds: f64| {
            format!(
                "{} {}",
                significant(seconds / unit.si_factor(), 4),
                unit.symbol()
            )
        };
        let top = self.frequencies.iter().copied().fold(0.0, f64::max);
        self.input
            .model
            .outputs
            .iter()
            .zip(&self.taps)
            .filter_map(|(output, tap)| {
                let OutputKind::FieldMonitor {
                    field,
                    at: Sampling::Times { start, end, every },
                    ..
                } = &output.kind
                else {
                    return None;
                };
                let (_, grid, _) = tap.as_ref()?;
                let points = outputs::grid_points(grid);
                let asked = every.as_ref().and_then(ExpressionValue::constant);
                let every = outputs::snapshot_every(asked, top, dt);
                let components = if field.is_scalar() { 1 } else { 3 };
                let bytes = (points * components * 8) as f64;
                let how = format!(
                    "every {every} time step{} ({}{}), {points} point{}, {} a snapshot as f64",
                    if every == 1 { "" } else { "s" },
                    shown(every as f64 * dt),
                    if asked.is_none() { ", automatic" } else { "" },
                    if points == 1 { "" } else { "s" },
                    memory(bytes)
                );
                let span = match (
                    start.constant(),
                    end.as_ref().and_then(ExpressionValue::constant),
                ) {
                    (Some(start), Some(end)) => {
                        let period = every as f64 * dt;
                        let count = ((end - start) / period + 1e-9).floor() as usize + 1;
                        format!("{count} snapshots, {}", memory(count as f64 * bytes))
                    }
                    _ => "until the run stops".to_owned(),
                };
                Some((output.name.clone(), format!("{how}; {span}")))
            })
            .collect()
    }

    /// Adds [`Self::monitor_estimates`] to a mesh diagnostic, each as the
    /// text `monitor: <name>`.
    pub fn describe_monitors(&self, dt: f64, mesh: &mut DiagnosticResult<Array>) {
        for (name, text) in self.monitor_estimates(dt) {
            mesh.values.insert(
                format!("monitor: {name}"),
                crate::jobs::results::DiagnosticValue::Text(text),
            );
        }
    }

    /// Starts recording a time-domain run, stepping by `dt`: of `terminal`
    /// alone, or of `drives` together when `terminal` is `None`.
    pub fn time_run(&self, terminal: Option<Terminal>, drives: &[Drive], dt: f64) -> TimeRun<'_> {
        let mut surfaces = 0;
        let outputs = self
            .input
            .model
            .outputs
            .iter()
            .zip(&self.taps)
            .map(|(output, tap)| {
                if let OutputKind::FarField {
                    frequency, step, ..
                } = &output.kind
                {
                    let surface = surfaces;
                    surfaces += 1;
                    return TimeOutput::FarField(Box::new(far::FarRecording::new(
                        surface,
                        &self.huygens[surface],
                        frequency.constant().unwrap_or_default(),
                        step.as_ref()
                            .and_then(ExpressionValue::constant)
                            .unwrap_or(far::DEFAULT_STEP),
                        self.every,
                    )));
                }
                TimeOutput::new(
                    &output.kind,
                    tap.as_ref(),
                    &self.frequencies,
                    dt,
                    self.every,
                    self.input.recording,
                )
            })
            .collect();
        TimeRun {
            plan: self,
            terminal,
            outputs,
            waves: TimeWaves::new(self, drives, dt),
            balance: self
                .wants_balance()
                .then(|| TimeBalance::new(self, dt, self.every)),
            dt,
            checks: None,
        }
    }

    /// Starts recording a frequency-domain run of `terminal`.
    pub fn frequency_run(&self, terminal: Terminal, incident: Incident) -> FrequencyRun<'_> {
        let outputs = self
            .input
            .model
            .outputs
            .iter()
            .zip(&self.taps)
            .map(|(output, tap)| {
                FrequencyOutput::new(&output.kind, tap.as_ref(), &self.frequencies)
            })
            .collect();
        FrequencyRun {
            plan: self,
            terminal,
            outputs,
            waves: FrequencyWaves::new(self, terminal, incident),
            balance: self
                .wants_balance()
                .then(|| FrequencyBalance::new(self.lossy.len(), self.frequencies.len())),
        }
    }

    fn wants_balance(&self) -> bool {
        self.input
            .model
            .outputs
            .iter()
            .any(|output| matches!(output.kind, OutputKind::EnergyBalance {}))
    }

    /// The S-matrices from the columns of every run, as outputs of the
    /// whole job: none from a simultaneous run, which excites no port alone.
    pub fn finish(
        &self,
        columns: &HashMap<Terminal, Column>,
    ) -> Result<Vec<OutputResult<Array>>, String> {
        let mut results = Vec::new();
        if self.input.setup.setup.simultaneous().is_some() {
            return Ok(results);
        }
        let mut conversion = 0;
        for output in &self.input.model.outputs {
            if let OutputKind::SParameters {
                ports: Some(ports),
                conversion: wanted,
            } = &output.kind
            {
                let index = wanted.is_some().then(|| {
                    conversion += 1;
                    conversion - 1
                });
                results.push(OutputResult {
                    output: output.id,
                    name: output.name.clone(),
                    copy: output.copy,
                    terminal: None,
                    point: None,
                    data: waves::s_matrix(self, ports, columns, index)?,
                });
            }
        }
        Ok(results)
    }

    fn port_exits(&self) -> impl Iterator<Item = (usize, Terminal, &Exit)> {
        self.exits
            .iter()
            .enumerate()
            .filter_map(|(index, exit)| match exit.kind {
                ExitKind::Port { terminal, .. } => Some((index, terminal, exit)),
                ExitKind::Face(_) => None,
            })
    }

    /// The port modes of the ports `ids`, in that order.
    fn ports_of(&self, ids: &[ExcitationId]) -> Result<Vec<(usize, Terminal, &Exit)>, String> {
        let mut ports = Vec::new();
        for id in ids {
            let modes: Vec<_> = self
                .port_exits()
                .filter(|(_, terminal, _)| terminal.excitation == *id)
                .collect();
            if modes.is_empty() {
                return Err(format!("excitation {id} is not a port"));
            }
            ports.extend(modes);
        }
        Ok(ports)
    }
}

/// When a time step's fields are known: E's time, and H's, half a step
/// earlier in a leapfrog scheme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Times {
    pub e: f64,
    pub h: f64,
}

/// The recording of one time-domain run.
pub struct TimeRun<'a> {
    plan: &'a Plan<'a>,
    /// The terminal it solves alone, or `None` for drives together.
    terminal: Option<Terminal>,
    outputs: Vec<TimeOutput>,
    waves: TimeWaves,
    balance: Option<TimeBalance>,
    dt: f64,
    /// The last check's modes and completed spectra, once extrapolating.
    checks: Option<Checks>,
}

/// What the last settling check found, per kept signal.
#[derive(Default)]
struct Checks {
    modes: Vec<Modes>,
    /// `None` for a signal that had died out.
    estimates: Vec<Option<Vec<Complex>>>,
}

impl TimeRun<'_> {
    /// Keeps every signal from now on, so that the run can stop early and
    /// be extrapolated.
    pub fn extrapolating(mut self) -> Self {
        self.waves.keep_histories();
        self.checks = Some(Checks::default());
        self
    }

    /// The highest frequency any transform is taken at, Hz.
    fn top_frequency(&self) -> f64 {
        self.plan
            .frequencies
            .iter()
            .copied()
            .chain(
                self.plan
                    .conversions
                    .iter()
                    .flat_map(|shifted| shifted.frequencies.iter().copied()),
            )
            .chain(self.outputs.iter().map(TimeOutput::top_frequency))
            .chain(std::iter::once(self.waves.top_frequency()))
            .fold(0.0, f64::max)
    }

    /// Each kept signal with its transform at the plan's frequencies: the
    /// waves' and sources', then the probes'.
    fn recorded(&self) -> Vec<(waves::Recorded<'_>, &spectral::Dft)> {
        let mut signals: Vec<_> = self
            .waves
            .signals()
            .into_iter()
            .zip(self.waves.transforms())
            .collect();
        signals.extend(
            self.outputs
                .iter()
                .filter_map(|output| Some((output.recorded()?, output.transform()?))),
        );
        signals
    }

    /// Takes every transform at frequency `k` from `other`, a run of the
    /// same plan driven by a tone there. Time signals, energy totals and
    /// bands' absolute spectra stay this run's.
    pub fn adopt(&mut self, other: &TimeRun, k: usize) {
        self.waves.adopt(&other.waves, k);
        for (mine, theirs) in self.outputs.iter_mut().zip(&other.outputs) {
            mine.adopt(theirs, k, &self.plan.frequencies);
        }
        if let (Some(mine), Some(theirs)) = (&mut self.balance, &other.balance) {
            mine.adopt(theirs, k);
        }
    }

    /// Joins `other`, a run of the same plan that stepped the imaginary
    /// part of the complex field this one stepped the real part of, as
    /// Bloch-periodic runs do: every transform becomes the complex
    /// field's, and the energies over the run add. Time signals and
    /// snapshots stay the real part.
    pub fn join_imaginary(&mut self, other: &TimeRun) {
        self.waves.join_imaginary(&other.waves);
        for (mine, theirs) in self.outputs.iter_mut().zip(&other.outputs) {
            mine.join_imaginary(theirs);
        }
        if let (Some(mine), Some(theirs)) = (&mut self.balance, &other.balance) {
            mine.join_imaginary(theirs);
        }
    }

    /// The arithmetic one [`Self::settled`] takes, roughly.
    pub fn check_work(&self) -> f64 {
        self.recorded().len() as f64 * extrapolation::CHECK_WORK
    }

    /// Fits the modes each kept signal rings with since `after` (s), when
    /// the drives ended, and completes its spectrum with them. True once
    /// every completed spectrum, divided by the reference signal's as
    /// S-parameters are, moved less than `level` (of its largest value)
    /// since the last check. Needs [`Self::extrapolating`].
    pub fn settled(&mut self, after: f64, level: f64) -> bool {
        let top = self.top_frequency();
        let reference = self.waves.signal();
        let mut modes = Vec::new();
        let mut estimates = Vec::new();
        let mut fitted = true;
        for (signal, transform) in self.recorded() {
            if extrapolation::decayed(&signal, after) {
                modes.push(Modes::default());
                estimates.push(None);
                continue;
            }
            match extrapolation::modes(&signal, after, top) {
                Ok(found) => {
                    estimates.push(Some(extrapolation::estimate(transform, &found, reference)));
                    modes.push(found);
                }
                Err(_) => {
                    fitted = false;
                    modes.push(Modes::default());
                    estimates.push(None);
                }
            }
        }
        let Some(checks) = &mut self.checks else {
            return false;
        };
        let settled = fitted
            && !estimates.is_empty()
            && estimates.len() == checks.estimates.len()
            && estimates
                .iter()
                .zip(&checks.estimates)
                .all(|(current, previous)| match (current, previous) {
                    (None, _) => true,
                    (Some(current), Some(previous)) => {
                        extrapolation::change(previous, current) <= level
                    }
                    (Some(_), None) => false,
                });
        *checks = Checks { modes, estimates };
        settled
    }

    /// Completes every transform the kept signals feed with what their
    /// modes since `after` (s) would add after the last step. Returns
    /// warnings for what cannot be completed.
    pub fn extrapolate(&mut self, after: f64) -> Vec<String> {
        let top = self.top_frequency();
        let mut warnings = Vec::new();
        // The last check's modes, fitted up to this step.
        let checked = self.checks.take().map(|checks| checks.modes);
        let mut all = match checked {
            Some(modes) if modes.len() == self.recorded().len() => modes,
            _ => self
                .recorded()
                .iter()
                .map(|(signal, _)| {
                    if extrapolation::decayed(signal, after) {
                        return Modes::default();
                    }
                    extrapolation::modes(signal, after, top).unwrap_or_else(|error| {
                        warnings.push(format!("a signal could not be extrapolated: {error}"));
                        Modes::default()
                    })
                })
                .collect(),
        }
        .into_iter();
        let waves: Vec<_> = all.by_ref().take(self.waves.signals().len()).collect();
        let probes: Vec<_> = self
            .outputs
            .iter()
            .map(|output| {
                output.transform()?;
                output.recorded().and_then(|_| all.next())
            })
            .collect();
        self.waves.extrapolate(self.plan, &waves);
        for (output, modes) in self.outputs.iter_mut().zip(&probes) {
            if let Some(modes) = modes {
                output.extrapolate(modes);
            }
        }
        for (output, recorded) in self.plan.input.model.outputs.iter().zip(&self.outputs) {
            if recorded.transforms_fields() {
                warnings.push(format!(
                    "'{}' holds the field's transform up to the early stop: fields are not \
                     extrapolated",
                    output.name
                ));
            }
        }
        if self.balance.is_some() {
            warnings.push(
                "the power balance's spectra stop at the early stop: fields are not extrapolated"
                    .into(),
            );
        }
        warnings
    }

    /// The taps record call `call` samples (0 is the call before the first
    /// step) and what each needs, into `reads`; `time` gives each call's
    /// times. For a solver that fetches only what the recording reads.
    pub fn reads(
        &self,
        call: usize,
        time: &impl Fn(usize) -> Times,
        reads: &mut Vec<(usize, Needs)>,
    ) {
        reads.extend(
            self.outputs
                .iter()
                .filter_map(|output| output.reads(call, time, self.dt)),
        );
    }

    /// Records the fields after a step: E at `times.e`, H at `times.h`;
    /// `signal` is the reference signal and `drives` each drive's value
    /// (its signal times its amplitude, delayed), at E's time. Call it
    /// once before the first step too, with the initial fields.
    pub fn step(&mut self, fields: &impl Fields<f64>, times: Times, signal: f64, drives: &[f64]) {
        for output in &mut self.outputs {
            output.record(fields, times, signal, self.dt);
        }
        self.waves.record(self.plan, fields, signal, drives);
        if let Some(balance) = &mut self.balance {
            balance.record(self.plan, fields, times);
        }
    }

    /// The run's results; `stored` is the energy still in the domain and
    /// `modulation` what time-varying materials gave the field over the
    /// run, both in the energy unit of the dimension.
    /// `stored` is the energy the domain and its elements still hold,
    /// `modulation` what time-varying materials and elements gave, and
    /// `dissipated` what elements' resistances took, over the whole run.
    pub fn finish(self, stored: f64, modulation: f64, dissipated: f64) -> Run {
        let plan = self.plan;
        let warnings = series_warnings(plan, &self.outputs);
        let signal = self.waves.signal();
        let dimension = plan.input.model.domain.dimension;
        let mut outputs = Vec::new();
        let mut balance = self.balance.map(|balance| {
            balance.finish(
                plan,
                &self.waves,
                units(dimension),
                Books {
                    stored,
                    modulation,
                    dissipated,
                },
            )
        });
        let mut port_signals = self.waves.port_signals(plan).into_iter();
        let mut surfaces = plan.huygens.iter();
        for (output, recorded) in plan.input.model.outputs.iter().zip(self.outputs) {
            let data = match recorded {
                TimeOutput::Balance => balance.take(),
                TimeOutput::FarField(recording) => {
                    let surface = surfaces.next().expect("a surface per far field");
                    let powers = self.waves.far_powers(plan, recording.frequency);
                    Some(recording.finish(surface, dimension, powers))
                }
                TimeOutput::PortSignals => port_signals.next().flatten(),
                recorded => recorded.finish(signal, &plan.frequencies),
            };
            if let Some(data) = data {
                outputs.push(OutputResult {
                    output: output.id,
                    name: output.name.clone(),
                    copy: output.copy,
                    terminal: self.terminal,
                    point: None,
                    data,
                });
            }
        }
        if self.terminal.is_none() {
            let waves = self.waves.port_waves(plan);
            for output in &plan.input.model.outputs {
                let OutputKind::SParameters {
                    ports: Some(ports), ..
                } = &output.kind
                else {
                    continue;
                };
                match waves::active(plan, ports, &waves) {
                    Ok(data) => outputs.push(OutputResult {
                        output: output.id,
                        name: output.name.clone(),
                        copy: output.copy,
                        terminal: None,
                        point: None,
                        data,
                    }),
                    Err(error) => tracing::warn!("S-parameters '{}': {error}", output.name),
                }
            }
        }
        let (column, diagnostics) = self.waves.finish(plan, self.terminal);
        Run {
            outputs,
            diagnostics,
            column: column
                .zip(self.terminal)
                .map(|(column, terminal)| (terminal, column)),
            warnings,
        }
    }
}

/// A time monitor larger than this, in bytes, is noted in the warnings.
const LARGE_SERIES_BYTES: f64 = 1e9;

/// Notes on time monitors that stopped at their limit before the run
/// ended, or that kept more than [`LARGE_SERIES_BYTES`].
fn series_warnings(plan: &Plan, outputs: &[TimeOutput]) -> Vec<String> {
    let unit = plan.input.project.units().time;
    let shown = |seconds: f64| {
        format!(
            "{} {}",
            significant(seconds / unit.si_factor(), 4),
            unit.symbol()
        )
    };
    let advice = "have it sample every so many steps, give it a start and an end, a smaller region or a lower precision";
    plan.input
        .model
        .outputs
        .iter()
        .zip(outputs)
        .filter_map(|(output, recorded)| {
            let kept = recorded.series_kept()?;
            let size = format!(
                "{} as f64, {} packed",
                memory(kept.values as f64 * 8.0),
                memory(kept.bytes as f64)
            );
            if kept.cut {
                Some(format!(
                    "'{}' kept only its first {} snapshots ({size}), up to {}: the most a \
                     monitor keeps, so the rest of the run is not in it; {advice}",
                    output.name,
                    kept.snapshots,
                    shown(kept.last)
                ))
            } else if kept.values as f64 * 8.0 > LARGE_SERIES_BYTES {
                Some(format!(
                    "'{}' kept {} snapshots, {size}, which take long to load; {advice}",
                    output.name, kept.snapshots
                ))
            } else {
                None
            }
        })
        .collect()
}

/// The recording of one frequency-domain run.
pub struct FrequencyRun<'a> {
    plan: &'a Plan<'a>,
    terminal: Terminal,
    outputs: Vec<FrequencyOutput>,
    waves: FrequencyWaves,
    balance: Option<FrequencyBalance>,
}

impl FrequencyRun<'_> {
    /// Records the phasors solved at `frequency`, one of
    /// [`Plan::solve_frequencies`], for a drive of `cos(2πft)` times the
    /// incident amplitude.
    pub fn at(&mut self, frequency: f64, fields: &impl Fields<Complex>) {
        let plan = self.plan;
        let index = plan.frequencies.iter().position(|&f| f == frequency);
        for output in &mut self.outputs {
            output.record(fields, frequency, index);
        }
        if let Some(index) = index {
            self.waves.record(fields, index);
            if let Some(balance) = &mut self.balance {
                balance.record(fields, index, frequency);
            }
        }
    }

    pub fn finish(self) -> Run {
        let plan = self.plan;
        let dimension = plan.input.model.domain.dimension;
        let mut balance = self
            .balance
            .map(|balance| balance.finish(plan, &self.waves, units(dimension).0));
        let mut outputs = Vec::new();
        for (output, recorded) in plan.input.model.outputs.iter().zip(self.outputs) {
            let data = match recorded {
                FrequencyOutput::Balance => balance.take(),
                recorded => recorded.finish(&plan.frequencies),
            };
            if let Some(data) = data {
                outputs.push(OutputResult {
                    output: output.id,
                    name: output.name.clone(),
                    copy: output.copy,
                    terminal: Some(self.terminal),
                    point: None,
                    data,
                });
            }
        }
        Run {
            outputs,
            diagnostics: Vec::new(),
            column: self.waves.column().map(|column| (self.terminal, column)),
            warnings: Vec::new(),
        }
    }
}

/// `value` with `digits` significant digits and no exponent: `0.004744`,
/// `12.35`, `1235`.
fn significant(value: f64, digits: i32) -> String {
    if value == 0.0 || !value.is_finite() {
        return format!("{value}");
    }
    let magnitude = value.abs().log10().floor() as i32;
    let decimals = (digits - 1 - magnitude).max(0) as usize;
    format!("{value:.decimals$}")
}

/// A size in bytes, in kB, MB or GB.
fn memory(bytes: f64) -> String {
    match bytes {
        b if b < 1e3 => format!("{b:.0} B"),
        b if b < 1e6 => format!("{} kB", significant(b / 1e3, 3)),
        b if b < 1e9 => format!("{} MB", significant(b / 1e6, 3)),
        b => format!("{} GB", significant(b / 1e9, 3)),
    }
}
