//! Excitations: where and how a signal drives the fields.
//!
//! An excitation refers to a signal and says how it enters the domain: as a
//! plane wave given by angles, or through a port with its modes. A
//! waveguide port sits on a domain face, or a stretch of one in 2D: in 1D
//! its modes are TEM, each with a polarization angle; in 2D they are the
//! eigenmodes of the face's cross-section, by system and number. A discrete port
//! is a source with an internal impedance at a point inside the domain, a
//! sheet across it in 1D. Each port mode is a terminal of the S-matrix.
//! Voltage and current sources are ideal sources inside the domain: they
//! drive, but are not ports and have no S-parameters. A current density
//! drives a current spread over a region, its density varying in space. A
//! field source injects fields recorded elsewhere, carried in the project.

use crate::{
    data::{
        anchors::{Placing, PlacingPatch, Spot},
        collection::{Collection, Entity, entity_id},
        domain::{Dimension, Face},
        element::{Circuit, PITCH, check_end},
        field::{
            ExprField, ExprInfo, FieldSet, FieldSpec, Quantity, check_fields, create_fields,
            delete_fields, field_ids, field_infos, field_specs, replace_fields,
        },
        geometry::{Axis, Point, Region},
        project::ProjectError,
        signal::SignalId,
    },
    expressions::{
        ExpressionId,
        engine::{ChangeSet, Engine, VariableDependencies},
    },
    jobs::results::Complex,
};
use serde::{Deserialize, Serialize};

entity_id!(ExcitationId);

/// The direction a plane wave travels in, as spherical angles in degrees:
/// `theta` from +z, `phi` from +x towards +y.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Direction<F> {
    pub theta: F,
    pub phi: F,
}

/// The way a tilted line runs through a waveguide port's face: a vector
/// of any length, its sign either way.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineDirection<F> {
    pub x: F,
    pub y: F,
    pub z: F,
}

/// The most a port's line may lean off its face's normal, degrees.
pub const MAX_TILT: f64 = 60.0;

/// The direction of the electric field: `angle` in degrees. For a plane
/// wave it turns E from θ̂ towards φ̂ of its direction; for a 1D TEM mode
/// from +x towards +y.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Polarization<F> {
    pub angle: F,
}

/// A mode of a port. Each mode is a terminal: it is excited in a run of its
/// own and has its own row and column in the S-matrix.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Mode<F> {
    /// A TEM mode with a known field direction, as a 1D line carries. In
    /// 2D, on a face of one material or a parallel-plate line, it is
    /// eigenmode 1 of the system its angle picks. In 3D, of TEM modes
    /// with no mean E, as several conductors in a closed box carry, it is
    /// the one its voltage path sees most.
    Tem {
        polarization: Polarization<F>,
        /// The path its line impedance takes its voltage along, on a 2D or
        /// 3D waveguide port's face.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        voltage: Option<ModeVoltage<F>>,
        /// The loop its line impedance takes its current around, on a 3D
        /// waveguide port's face.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        current: Option<Region<F>>,
    },
    /// The `number`-th mode (from 1) of the port's cross-section by
    /// falling effective index: in 2D of `system` on its line, which 2D
    /// requires; in 3D of the face, whose modes are hybrid, without one.
    Eigenmode {
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        system: Option<System>,
        number: u32,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        voltage: Option<ModeVoltage<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        current: Option<Region<F>>,
    },
}

/// A voltage path on a port's face, from `position` to `end`: points with
/// only the face's tangent axes, x and y on z faces, y and z on x faces, z
/// and x on y faces; in 2D x on z faces and z on x faces. V is the
/// potential of `position` over `end`.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeVoltage<F> {
    pub position: Point<F>,
    pub end: Point<F>,
}

impl<F> Mode<F> {
    /// Its line impedance's voltage path and current loop, where given.
    pub fn line(&self) -> (Option<&ModeVoltage<F>>, Option<&Region<F>>) {
        match self {
            Mode::Tem {
                voltage, current, ..
            }
            | Mode::Eigenmode {
                voltage, current, ..
            } => (voltage.as_ref(), current.as_ref()),
        }
    }
}

/// One of the two independent systems of 2D fields.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum System {
    /// E along y: Eᵧ, Hₓ, H_z.
    TeY,
    /// E in the plane: Hᵧ, Eₓ, E_z.
    TmY,
}

impl System {
    pub fn name(self) -> &'static str {
        match self {
            System::TeY => "te_y",
            System::TmY => "tm_y",
        }
    }
}

/// The part of a face a port takes: a stretch along it in 2D, a
/// rectangle of its two tangent axes in 3D.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum PortRegion<F> {
    Span(Span<F>),
    /// `min` and `max` with exactly the face's tangent axes: x and y on z
    /// faces, y and z on x faces, z and x on y faces.
    Rectangle(Region<F>),
}

/// A stretch of a face along its own axis (x on z faces, z on x faces),
/// constant lengths.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Span<F> {
    pub start: F,
    pub end: F,
}

/// The device a discrete port feeds, such as a chip: an RLC circuit or a
/// Touchstone block. The run drives through the port's impedance; results
/// and goals refer S to the load as power waves, which for a linear
/// structure is what driving through the load would give.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PortLoad<F> {
    pub circuit: Circuit<F>,
}

impl<F> PortLoad<F> {
    /// Its impedance at `omega` (rad/s), from values in SI: `None` for a
    /// circuit that is neither RLC nor a Touchstone block, or whose block
    /// cannot be fitted.
    pub fn impedance(&self, omega: f64, value: impl Fn(&F) -> Option<f64>) -> Option<Complex> {
        circuit_impedance(&self.circuit, omega, value)
    }
}

/// A one-port circuit's impedance at `omega` (rad/s), values in SI.
pub fn circuit_impedance<F>(
    circuit: &Circuit<F>,
    omega: f64,
    value: impl Fn(&F) -> Option<f64>,
) -> Option<Complex> {
    use crate::data::element::Topology;
    let jw = Complex::new(0.0, omega);
    match circuit {
        Circuit::Rlc {
            topology,
            resistance,
            inductance,
            capacitance,
        } => {
            let r = resistance.as_ref().map(&value);
            let l = inductance.as_ref().map(&value);
            let c = capacitance.as_ref().map(&value);
            let parts = [r, l, c];
            if parts.iter().any(|part| matches!(part, Some(None))) {
                return None;
            }
            let [r, l, c] = parts.map(Option::flatten);
            match topology {
                Topology::Series => Some(
                    Complex::new(r.unwrap_or(0.0), 0.0)
                        + l.map_or(Complex::ZERO, |l| jw * l)
                        + c.map_or(Complex::ZERO, |c| Complex::new(1.0, 0.0) / (jw * c)),
                ),
                Topology::Parallel => {
                    let y = r.map_or(Complex::ZERO, |r| Complex::new(1.0 / r, 0.0))
                        + l.map_or(Complex::ZERO, |l| Complex::new(1.0, 0.0) / (jw * l))
                        + c.map_or(Complex::ZERO, |c| jw * c);
                    Some(Complex::new(1.0, 0.0) / y)
                }
            }
        }
        Circuit::Touchstone(block) if block.ports == 1 => {
            let y = block.fit().ok()?.at(omega / std::f64::consts::TAU)[0];
            Some(Complex::new(1.0, 0.0) / y)
        }
        Circuit::Touchstone(_) => None,
        Circuit::Diode(_) | Circuit::Netlist(_) => None,
    }
}

/// How an excitation drives the fields. `F` is the field type: sources in
/// requests, fields in saved projects, values in the model.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ExcitationKind<F> {
    /// A plane wave entering the domain; `amplitude` is its peak electric
    /// field in V/m.
    PlaneWave {
        direction: Direction<F>,
        polarization: Polarization<F>,
        amplitude: F,
        /// The minor axis of E's ellipse over its major one, from −1 to 1:
        /// 0 (or absent) is linear, ±1 circular. Positive turns E from the
        /// polarization towards direction × polarization, right-handed by
        /// IEEE. `amplitude` and `polarization` are the major axis.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        ellipticity: Option<F>,
        /// Where the minor axis is a quarter period behind, in the project's
        /// frequency unit; absent means the middle of the frequencies of
        /// interest. The wave is exactly elliptical there.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        reference_frequency: Option<F>,
    },
    /// A waveguide port on a domain face with its modes, at least one.
    /// S-parameters are referred to `reference_impedance` (Ω); absent means
    /// the port's own line impedance, which in 1D is the wave impedance of
    /// the medium at the face. Read as `port` too, its former name.
    #[serde(alias = "port")]
    WaveguidePort {
        face: Face,
        /// The part of the face the port takes: a stretch in 2D, a
        /// rectangle in 3D; absent, all of it.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        region: Option<PortRegion<F>>,
        modes: Vec<Mode<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        reference_impedance: Option<F>,
        /// The distance from the face to the plane its waves are referred
        /// to, a length: positive outward, as if the line went on beyond
        /// the face; negative inward. Absent means the face itself.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        reference_plane: Option<F>,
        /// In 3D, the way the line runs through the face, when it crosses
        /// at a slant, up to [`MAX_TILT`] off the normal; absent, along
        /// the normal. The reference plane is then measured along it.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        direction: Option<LineDirection<F>>,
    },
    /// A source in series with `impedance` (Ω, 50 when absent) at
    /// `position`, strictly inside the domain: in 1D a sheet across it.
    /// Its S-parameters are referred to its impedance; each mode is a
    /// terminal with a polarization, at least one.
    DiscretePort {
        position: Point<F>,
        /// In 2D, the other end of the edge it spans in the plane, along x
        /// or z; absent, it spans an edge along y through `position`.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end: Option<Point<F>>,
        modes: Vec<Mode<F>>,
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        impedance: Option<F>,
        /// The device the port feeds, such as a chip, whose impedance
        /// changes with frequency: results and goals refer S to it as
        /// power waves.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        load: Option<PortLoad<F>>,
    },
    /// An ideal voltage source at `position`, strictly inside the domain,
    /// driving `voltage` (V) at the signal's peak along `polarization`.
    /// Idle, while another excitation drives, it is a short. In 1D it is a
    /// sheet: a square array of sources of period `pitch`, each across a
    /// gap `pitch`.
    VoltageSource {
        position: Point<F>,
        /// In 2D, the other end of the edge it spans in the plane, along x
        /// or z; absent, it spans an edge along y through `position`.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end: Option<Point<F>>,
        polarization: Polarization<F>,
        pitch: F,
        voltage: F,
    },
    /// An ideal current source at `position`, strictly inside the domain,
    /// driving `current` (A) at the signal's peak along `polarization`.
    /// Idle, it is open. In 1D a square array of period `pitch`.
    CurrentSource {
        position: Point<F>,
        /// In 2D, the other end of the edge it spans in the plane, along x
        /// or z; absent, it spans an edge along y through `position`.
        #[serde(default = "none", skip_serializing_if = "Option::is_none")]
        end: Option<Point<F>>,
        polarization: Polarization<F>,
        pitch: F,
        current: F,
    },
    /// An impressed current density in `region`, inside the domain, along
    /// `polarization`: `density` (A/m², SI) at the signal's peak, which may
    /// vary with `$x`, `$y` and `$z`. Idle, it is not there.
    CurrentDensity {
        region: Region<F>,
        polarization: Polarization<F>,
        density: F,
    },
    /// Fields imported onto a plane inside the domain, at `position` in
    /// 1D, launching the wave they carry along `direction`: θ 0 (along +z)
    /// or 180 in 1D. `data` holds the tangential E and H over time, in SI.
    /// The excitation's signal is only what spectra are referred to: the
    /// signal the fields were recorded with.
    FieldSource {
        position: Point<F>,
        direction: Direction<F>,
        data: FieldData,
    },
}

/// Tangential fields sampled on a plane every `step` from `start` (s): E
/// (V/m) and H (A/m) along x and y, at the same times.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldData {
    pub start: f64,
    pub step: f64,
    pub e: Vec<[f64; 2]>,
    pub h: Vec<[f64; 2]>,
}

impl FieldData {
    /// Checks that it has a positive step, at least two samples of E and H
    /// each, as many of one as of the other, and only finite values.
    pub fn check(&self) -> Result<(), String> {
        if !(self.step > 0.0 && self.step.is_finite()) {
            return Err(format!("its step must be positive, not {}", self.step));
        }
        if !self.start.is_finite() {
            return Err(format!("its start must be finite, not {}", self.start));
        }
        if self.e.len() != self.h.len() {
            return Err(format!(
                "it has {} samples of E but {} of H",
                self.e.len(),
                self.h.len()
            ));
        }
        if self.e.len() < 2 {
            return Err("it needs at least two samples".into());
        }
        if self
            .e
            .iter()
            .chain(&self.h)
            .flatten()
            .any(|value| !value.is_finite())
        {
            return Err("its samples must be finite".into());
        }
        Ok(())
    }
}

/// `None`, without the `Default` bound `#[serde(default)]` puts on `F`.
fn none<T>() -> Option<T> {
    None
}

pub static AMPLITUDE: FieldSpec = FieldSpec::constant("amplitude", Quantity::ElectricField);
pub static ELLIPTICITY: FieldSpec =
    FieldSpec::constant("ellipticity", Quantity::Dimensionless).unit();
pub static REFERENCE_FREQUENCY: FieldSpec =
    FieldSpec::constant("reference_frequency", Quantity::Frequency).positive();
pub static REFERENCE_IMPEDANCE: FieldSpec =
    FieldSpec::constant("reference_impedance", Quantity::Impedance).positive();
pub static IMPEDANCE: FieldSpec = FieldSpec::constant("impedance", Quantity::Impedance).positive();
pub static REFERENCE_PLANE: FieldSpec = FieldSpec::constant("reference_plane", Quantity::Length);
pub static SPAN_START: FieldSpec = FieldSpec::constant("start", Quantity::Length);
pub static SPAN_END: FieldSpec = FieldSpec::constant("end", Quantity::Length);
pub static THETA: FieldSpec = FieldSpec::constant("theta", Quantity::Angle);
pub static DIRECTION_X: FieldSpec = FieldSpec::constant("x", Quantity::Dimensionless);
pub static DIRECTION_Y: FieldSpec = FieldSpec::constant("y", Quantity::Dimensionless);
pub static DIRECTION_Z: FieldSpec = FieldSpec::constant("z", Quantity::Dimensionless);
pub static PHI: FieldSpec = FieldSpec::constant("phi", Quantity::Angle);
pub static ANGLE: FieldSpec = FieldSpec::constant("angle", Quantity::Angle);
pub static VOLTAGE: FieldSpec = FieldSpec::constant("voltage", Quantity::Voltage);
pub static CURRENT: FieldSpec = FieldSpec::constant("current", Quantity::Current);
pub static DENSITY: FieldSpec = FieldSpec::varying(
    "density",
    Quantity::CurrentDensity,
    VariableDependencies::SPACE,
);

impl<F> FieldSet<F> for ExcitationKind<F> {
    type With<G> = ExcitationKind<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        match self {
            ExcitationKind::PlaneWave {
                direction,
                polarization,
                amplitude,
                ellipticity,
                reference_frequency,
            } => {
                let mut fields = vec![
                    ("direction.theta".to_owned(), &THETA, &direction.theta),
                    ("direction.phi".to_owned(), &PHI, &direction.phi),
                    ("polarization.angle".to_owned(), &ANGLE, &polarization.angle),
                    ("amplitude".to_owned(), &AMPLITUDE, amplitude),
                ];
                fields.extend(
                    ellipticity
                        .iter()
                        .map(|value| ("ellipticity".to_owned(), &ELLIPTICITY, value)),
                );
                fields.extend(reference_frequency.iter().map(|value| {
                    (
                        "reference_frequency".to_owned(),
                        &REFERENCE_FREQUENCY,
                        value,
                    )
                }));
                fields
            }
            ExcitationKind::WaveguidePort {
                region,
                modes,
                reference_impedance,
                reference_plane,
                direction,
                ..
            } => {
                let mut fields = mode_fields(modes);
                if let Some(direction) = direction {
                    fields.push(("direction.x".to_owned(), &DIRECTION_X, &direction.x));
                    fields.push(("direction.y".to_owned(), &DIRECTION_Y, &direction.y));
                    fields.push(("direction.z".to_owned(), &DIRECTION_Z, &direction.z));
                }
                match region {
                    Some(PortRegion::Span(region)) => {
                        fields.push(("region.start".to_owned(), &SPAN_START, &region.start));
                        fields.push(("region.end".to_owned(), &SPAN_END, &region.end));
                    }
                    Some(PortRegion::Rectangle(region)) => {
                        fields.extend(region.prefixed_fields("region."));
                    }
                    None => {}
                }
                fields.extend(reference_impedance.iter().map(|value| {
                    (
                        "reference_impedance".to_owned(),
                        &REFERENCE_IMPEDANCE,
                        value,
                    )
                }));
                fields.extend(
                    reference_plane
                        .iter()
                        .map(|value| ("reference_plane".to_owned(), &REFERENCE_PLANE, value)),
                );
                fields
            }
            ExcitationKind::DiscretePort {
                position,
                end,
                modes,
                impedance,
                load,
            } => {
                let mut fields = position.prefixed_fields("position.");
                fields.extend(end_fields(end));
                fields.extend(mode_fields(modes));
                fields.extend(
                    impedance
                        .iter()
                        .map(|value| ("impedance".to_owned(), &IMPEDANCE, value)),
                );
                if let Some(load) = load {
                    fields.extend(
                        load.circuit
                            .fields()
                            .into_iter()
                            .map(|(path, spec, value)| {
                                (format!("load.circuit.{path}"), spec, value)
                            }),
                    );
                }
                fields
            }
            ExcitationKind::VoltageSource {
                position,
                end,
                polarization,
                pitch,
                voltage,
            } => source_fields(
                (position, end),
                polarization,
                pitch,
                ("voltage", &VOLTAGE, voltage),
            ),
            ExcitationKind::CurrentSource {
                position,
                end,
                polarization,
                pitch,
                current,
            } => source_fields(
                (position, end),
                polarization,
                pitch,
                ("current", &CURRENT, current),
            ),
            ExcitationKind::FieldSource {
                position,
                direction,
                ..
            } => {
                let mut fields = position.prefixed_fields("position.");
                fields.extend([
                    ("direction.theta".to_owned(), &THETA, &direction.theta),
                    ("direction.phi".to_owned(), &PHI, &direction.phi),
                ]);
                fields
            }
            ExcitationKind::CurrentDensity {
                region,
                polarization,
                density,
            } => {
                let mut fields = region.prefixed_fields("region.");
                fields.extend([
                    ("polarization.angle".to_owned(), &ANGLE, &polarization.angle),
                    ("density".to_owned(), &DENSITY, density),
                ]);
                fields
            }
        }
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> ExcitationKind<G> {
        match self {
            ExcitationKind::PlaneWave {
                direction,
                polarization,
                amplitude,
                ellipticity,
                reference_frequency,
            } => ExcitationKind::PlaneWave {
                direction: Direction {
                    theta: f(&THETA, direction.theta),
                    phi: f(&PHI, direction.phi),
                },
                polarization: Polarization {
                    angle: f(&ANGLE, polarization.angle),
                },
                amplitude: f(&AMPLITUDE, amplitude),
                ellipticity: ellipticity.map(|value| f(&ELLIPTICITY, value)),
                reference_frequency: reference_frequency
                    .map(|value| f(&REFERENCE_FREQUENCY, value)),
            },
            ExcitationKind::WaveguidePort {
                face,
                region,
                modes,
                reference_impedance,
                reference_plane,
                direction,
            } => ExcitationKind::WaveguidePort {
                direction: direction.map(|direction| LineDirection {
                    x: f(&DIRECTION_X, direction.x),
                    y: f(&DIRECTION_Y, direction.y),
                    z: f(&DIRECTION_Z, direction.z),
                }),
                face,
                region: region.map(|region| match region {
                    PortRegion::Span(region) => PortRegion::Span(Span {
                        start: f(&SPAN_START, region.start),
                        end: f(&SPAN_END, region.end),
                    }),
                    PortRegion::Rectangle(region) => PortRegion::Rectangle(region.map(f)),
                }),
                modes: map_modes(modes, f),
                reference_impedance: reference_impedance
                    .map(|value| f(&REFERENCE_IMPEDANCE, value)),
                reference_plane: reference_plane.map(|value| f(&REFERENCE_PLANE, value)),
            },
            ExcitationKind::DiscretePort {
                position,
                end,
                modes,
                impedance,
                load,
            } => ExcitationKind::DiscretePort {
                position: position.map(f),
                end: end.map(|end| end.map(f)),
                modes: map_modes(modes, f),
                impedance: impedance.map(|value| f(&IMPEDANCE, value)),
                load: load.map(|load| PortLoad {
                    circuit: load.circuit.map(f),
                }),
            },
            ExcitationKind::VoltageSource {
                position,
                end,
                polarization,
                pitch,
                voltage,
            } => ExcitationKind::VoltageSource {
                position: position.map(f),
                end: end.map(|end| end.map(f)),
                polarization: Polarization {
                    angle: f(&ANGLE, polarization.angle),
                },
                pitch: f(&PITCH, pitch),
                voltage: f(&VOLTAGE, voltage),
            },
            ExcitationKind::CurrentSource {
                position,
                end,
                polarization,
                pitch,
                current,
            } => ExcitationKind::CurrentSource {
                position: position.map(f),
                end: end.map(|end| end.map(f)),
                polarization: Polarization {
                    angle: f(&ANGLE, polarization.angle),
                },
                pitch: f(&PITCH, pitch),
                current: f(&CURRENT, current),
            },
            ExcitationKind::CurrentDensity {
                region,
                polarization,
                density,
            } => ExcitationKind::CurrentDensity {
                region: region.map(f),
                polarization: Polarization {
                    angle: f(&ANGLE, polarization.angle),
                },
                density: f(&DENSITY, density),
            },
            ExcitationKind::FieldSource {
                position,
                direction,
                data,
            } => ExcitationKind::FieldSource {
                position: position.map(f),
                direction: Direction {
                    theta: f(&THETA, direction.theta),
                    phi: f(&PHI, direction.phi),
                },
                data,
            },
        }
    }
}

/// The fields of an ideal source, its amplitude last.
/// The fields of an edge's other end, prefixed `end.`.
fn end_fields<F>(end: &Option<Point<F>>) -> Vec<(String, &'static FieldSpec, &F)> {
    end.as_ref()
        .map(|end| end.prefixed_fields("end."))
        .unwrap_or_default()
}

fn source_fields<'a, F>(
    (position, end): (&'a Point<F>, &'a Option<Point<F>>),
    polarization: &'a Polarization<F>,
    pitch: &'a F,
    (name, spec, amplitude): (&str, &'static FieldSpec, &'a F),
) -> Vec<(String, &'static FieldSpec, &'a F)> {
    let mut fields = position.prefixed_fields("position.");
    fields.extend(end_fields(end));
    fields.extend([
        ("polarization.angle".to_owned(), &ANGLE, &polarization.angle),
        ("pitch".to_owned(), &PITCH, pitch),
        (name.to_owned(), spec, amplitude),
    ]);
    fields
}

fn mode_fields<F>(modes: &[Mode<F>]) -> Vec<(String, &'static FieldSpec, &F)> {
    let mut fields = Vec::new();
    for (index, mode) in modes.iter().enumerate() {
        if let Mode::Tem { polarization, .. } = mode {
            fields.push((
                format!("modes[{index}].polarization.angle"),
                &ANGLE,
                &polarization.angle,
            ));
        }
        let (voltage, current) = mode.line();
        if let Some(voltage) = voltage {
            fields.extend(
                voltage
                    .position
                    .prefixed_fields(&format!("modes[{index}].voltage.position.")),
            );
            fields.extend(
                voltage
                    .end
                    .prefixed_fields(&format!("modes[{index}].voltage.end.")),
            );
        }
        if let Some(current) = current {
            fields.extend(current.prefixed_fields(&format!("modes[{index}].current.")));
        }
    }
    fields
}

fn map_modes<F, G>(
    modes: Vec<Mode<F>>,
    f: &mut impl FnMut(&'static FieldSpec, F) -> G,
) -> Vec<Mode<G>> {
    modes
        .into_iter()
        .map(|mode| match mode {
            Mode::Tem {
                polarization,
                voltage,
                current,
            } => Mode::Tem {
                polarization: Polarization {
                    angle: f(&ANGLE, polarization.angle),
                },
                voltage: voltage.map(|voltage| map_voltage(voltage, f)),
                current: current.map(|current| current.map(f)),
            },
            Mode::Eigenmode {
                system,
                number,
                voltage,
                current,
            } => Mode::Eigenmode {
                system,
                number,
                voltage: voltage.map(|voltage| map_voltage(voltage, f)),
                current: current.map(|current| current.map(f)),
            },
        })
        .collect()
}

fn map_voltage<F, G>(
    voltage: ModeVoltage<F>,
    f: &mut impl FnMut(&'static FieldSpec, F) -> G,
) -> ModeVoltage<G> {
    ModeVoltage {
        position: voltage.position.map(f),
        end: voltage.end.map(f),
    }
}

impl<F> ExcitationKind<F> {
    /// How many terminals, and so runs, the excitation has: one per port
    /// mode, one for a plane wave or a source.
    pub fn terminal_count(&self) -> usize {
        match self {
            ExcitationKind::WaveguidePort { modes, .. }
            | ExcitationKind::DiscretePort { modes, .. } => modes.len(),
            _ => 1,
        }
    }

    /// The port's modes; none for a plane wave or a source.
    pub fn modes(&self) -> &[Mode<F>] {
        match self {
            ExcitationKind::WaveguidePort { modes, .. }
            | ExcitationKind::DiscretePort { modes, .. } => modes,
            _ => &[],
        }
    }

    /// Whether it is a port, with S-parameters.
    pub fn is_port(&self) -> bool {
        matches!(
            self,
            ExcitationKind::WaveguidePort { .. } | ExcitationKind::DiscretePort { .. }
        )
    }

    /// Every point and box it gives, with the axes each has once placed:
    /// a port's rectangle and lines only the face's tangent axes.
    pub fn spots(&mut self, dimension: Dimension) -> Vec<Spot<'_, F>> {
        let all = dimension.axes().to_vec();
        let mut spots = Vec::new();
        let point = |path: String, point, axes: &Vec<Axis>| Spot::Point {
            path,
            point,
            axes: axes.clone(),
        };
        match self {
            ExcitationKind::PlaneWave { .. } => {}
            ExcitationKind::WaveguidePort {
                face,
                region,
                modes,
                ..
            } => {
                let face = *face;
                let tangents: Vec<Axis> = face
                    .tangents()
                    .into_iter()
                    .filter(|&axis| dimension.has(axis))
                    .collect();
                if let Some(PortRegion::Rectangle(region)) = region {
                    spots.push(Spot::Region {
                        path: "region".into(),
                        region,
                        axes: tangents.clone(),
                    });
                }
                for (index, mode) in modes.iter_mut().enumerate() {
                    let (Mode::Tem {
                        voltage, current, ..
                    }
                    | Mode::Eigenmode {
                        voltage, current, ..
                    }) = mode;
                    if let Some(ModeVoltage { position, end }) = voltage {
                        spots.push(point(
                            format!("modes[{index}].voltage.position"),
                            position,
                            &tangents,
                        ));
                        spots.push(point(format!("modes[{index}].voltage.end"), end, &tangents));
                    }
                    if let Some(current) = current {
                        spots.push(Spot::Region {
                            path: format!("modes[{index}].current"),
                            region: current,
                            axes: tangents.clone(),
                        });
                    }
                }
            }
            ExcitationKind::DiscretePort { position, end, .. }
            | ExcitationKind::VoltageSource { position, end, .. }
            | ExcitationKind::CurrentSource { position, end, .. } => {
                spots.push(point("position".into(), position, &all));
                if let Some(end) = end {
                    spots.push(point("end".into(), end, &all));
                }
            }
            ExcitationKind::CurrentDensity { region, .. } => spots.push(Spot::Region {
                path: "region".into(),
                region,
                axes: all,
            }),
            ExcitationKind::FieldSource { position, .. } => {
                spots.push(point("position".into(), position, &all));
            }
        }
        spots
    }

    /// A discrete port's or a source's two ends, which may span a gap.
    pub fn ends_mut(&mut self) -> Option<(&mut Point<F>, Option<&mut Point<F>>)> {
        match self {
            ExcitationKind::DiscretePort { position, end, .. }
            | ExcitationKind::VoltageSource { position, end, .. }
            | ExcitationKind::CurrentSource { position, end, .. } => Some((position, end.as_mut())),
            _ => None,
        }
    }

    /// Where a discrete port or a source is, inside the domain.
    pub fn position(&self) -> Option<&Point<F>> {
        match self {
            ExcitationKind::DiscretePort { position, .. }
            | ExcitationKind::VoltageSource { position, .. }
            | ExcitationKind::CurrentSource { position, .. }
            | ExcitationKind::FieldSource { position, .. } => Some(position),
            ExcitationKind::PlaneWave { .. }
            | ExcitationKind::WaveguidePort { .. }
            | ExcitationKind::CurrentDensity { .. } => None,
        }
    }

    /// In 2D, the other end of a discrete port's or a source's edge in the
    /// plane.
    pub fn end(&self) -> Option<&Point<F>> {
        match self {
            ExcitationKind::DiscretePort { end, .. }
            | ExcitationKind::VoltageSource { end, .. }
            | ExcitationKind::CurrentSource { end, .. } => end.as_ref(),
            _ => None,
        }
    }

    /// Checks what fields cannot: a port has at least one mode and a face of
    /// `dimension`, and a position the axes of `dimension`.
    pub fn check_shape(&self, dimension: Dimension) -> Result<(), ProjectError> {
        if self.is_port() && self.modes().is_empty() {
            return Err(ProjectError::InvalidExcitation(
                "a port needs at least one mode".into(),
            ));
        }
        if let Some(position) = self.position() {
            position
                .check_axes(dimension, "position")
                .map_err(ProjectError::DimensionMismatch)?;
        }
        if let Some(end) = self.end() {
            check_end(end, dimension)?;
        }
        if let ExcitationKind::WaveguidePort {
            face,
            region,
            direction,
            ..
        } = self
        {
            if direction.is_some() && dimension != Dimension::Three {
                return Err(ProjectError::DimensionMismatch(
                    "only a 3D port's line runs at a slant: a direction needs a 3D project".into(),
                ));
            }
            if !Face::of(dimension).contains(face) {
                return Err(ProjectError::DimensionMismatch(format!(
                    "{} projects have no face {}",
                    dimension.label(),
                    face.name()
                )));
            }
            match (region, dimension) {
                (None, _)
                | (Some(PortRegion::Span(_)), Dimension::Two)
                | (Some(PortRegion::Rectangle(_)), Dimension::Three) => {}
                (Some(_), Dimension::One) => {
                    return Err(ProjectError::DimensionMismatch(
                        "a 1D face is a point: a port takes all of it, without a region".into(),
                    ));
                }
                (Some(PortRegion::Rectangle(_)), _) => {
                    return Err(ProjectError::DimensionMismatch(
                        "a 2D port's region is a stretch of its face, { start, end }".into(),
                    ));
                }
                (Some(PortRegion::Span(_)), _) => {
                    return Err(ProjectError::DimensionMismatch(
                        "a 3D port's region is a rectangle of its face, { min, max }".into(),
                    ));
                }
            }
            if let Some(PortRegion::Rectangle(region)) = region {
                let tangents = face.tangents();
                for (corner, point) in [("min", &region.min), ("max", &region.max)] {
                    for axis in Axis::ALL {
                        let given = point.get(axis).is_some();
                        let wanted = tangents.contains(&axis);
                        if given != wanted && (given || point.anchor.is_none()) {
                            return Err(ProjectError::DimensionMismatch(format!(
                                "the region of a port on {} gives {} and {} of its corners, \
                                 not {}: region.{corner}",
                                face.name(),
                                tangents[0].name(),
                                tangents[1].name(),
                                axis.name()
                            )));
                        }
                    }
                }
            }
        }
        self.check_lines(dimension)?;
        for mode in self.modes() {
            let Mode::Eigenmode { number, system, .. } = mode else {
                continue;
            };
            match (system, dimension) {
                (None, Dimension::Two) => {
                    return Err(ProjectError::InvalidExcitation(
                        "a 2D eigenmode needs a system, te_y or tm_y".into(),
                    ));
                }
                (Some(_), Dimension::Three) => {
                    return Err(ProjectError::DimensionMismatch(
                        "3D modes are hybrid: a 3D eigenmode has a number, without a system".into(),
                    ));
                }
                _ => {}
            }
            if !matches!(self, ExcitationKind::WaveguidePort { .. }) {
                return Err(ProjectError::InvalidExcitation(
                    "a discrete port's modes are TEM".into(),
                ));
            }
            if dimension == Dimension::One {
                return Err(ProjectError::DimensionMismatch(
                    "1D ports have TEM modes only".into(),
                ));
            }
            if *number == 0 {
                return Err(ProjectError::InvalidExcitation(
                    "eigenmodes are numbered from 1".into(),
                ));
            }
        }
        if let ExcitationKind::CurrentDensity { region, .. } = self {
            region
                .check_axes(dimension, "region")
                .map_err(ProjectError::DimensionMismatch)?;
        }
        if let ExcitationKind::FieldSource { data, .. } = self {
            data.check().map_err(|error| {
                ProjectError::InvalidExcitation(format!("the field data: {error}"))
            })?;
        }
        Ok(())
    }
}

impl<F> ExcitationKind<F> {
    /// Checks the modes' voltage paths and current loops: only on a 2D or
    /// 3D waveguide port, loops only in 3D, no path on a 2D `te_y` mode,
    /// points with exactly the face's tangent axes, and a reference
    /// impedance only when every mode has one or the other.
    fn check_lines(&self, dimension: Dimension) -> Result<(), ProjectError> {
        let invalid = |message: String| Err(ProjectError::InvalidExcitation(message));
        let mismatch = |message: String| Err(ProjectError::DimensionMismatch(message));
        let (face, reference_impedance) = match self {
            ExcitationKind::WaveguidePort {
                face,
                reference_impedance,
                ..
            } => (Some(*face), reference_impedance.is_some()),
            _ => (None, false),
        };
        for (index, mode) in self.modes().iter().enumerate() {
            let (voltage, current) = mode.line();
            if voltage.is_none() && current.is_none() {
                if reference_impedance && dimension != Dimension::One {
                    return invalid(format!(
                        "a reference impedance needs every mode's line impedance, and mode                          {} has no voltage path or current loop: modes[{index}]",
                        index + 1
                    ));
                }
                continue;
            }
            let Some(face) = face else {
                return invalid(format!(
                    "only a waveguide port's modes take a voltage path or current loop:                      modes[{index}]"
                ));
            };
            if dimension == Dimension::One {
                return mismatch(format!(
                    "a 1D port's line impedance is the medium's, without a path or loop:                      modes[{index}]"
                ));
            }
            if current.is_some() && dimension == Dimension::Two {
                return mismatch(format!(
                    "a 2D loop measures the current along y, not along the line: give a                      voltage path instead: modes[{index}].current"
                ));
            }
            if voltage.is_some()
                && matches!(
                    mode,
                    Mode::Eigenmode {
                        system: Some(System::TeY),
                        ..
                    }
                )
            {
                return invalid(format!(
                    "a te_y mode's E is along y, with no voltage in the plane:                      modes[{index}].voltage"
                ));
            }
            let tangents: Vec<Axis> = match dimension {
                Dimension::Two => face
                    .tangents()
                    .into_iter()
                    .filter(|&axis| axis != Axis::Y)
                    .collect(),
                _ => face.tangents().to_vec(),
            };
            let mut points = Vec::new();
            if let Some(voltage) = voltage {
                points.push(("voltage.position", &voltage.position));
                points.push(("voltage.end", &voltage.end));
            }
            if let Some(current) = current {
                points.push(("current.min", &current.min));
                points.push(("current.max", &current.max));
            }
            for (what, point) in points {
                for axis in Axis::ALL {
                    let given = point.get(axis).is_some();
                    let wanted = tangents.contains(&axis);
                    if given != wanted && (given || point.anchor.is_none()) {
                        let names: Vec<&str> = tangents.iter().map(|axis| axis.name()).collect();
                        return mismatch(format!(
                            "a path or loop on {} gives {} of its points, not {}:                              modes[{index}].{what}",
                            face.name(),
                            names.join(" and "),
                            axis.name()
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

impl ExcitationKind<String> {
    /// A port on `face` with one TEM mode polarized along x, referred to
    /// its own line impedance.
    pub fn port(face: Face) -> Self {
        Self::port_with_angles(face, &["0"])
    }

    /// A port on `face` with a TEM mode for each polarization angle.
    pub fn port_with_angles(face: Face, angles: &[&str]) -> Self {
        ExcitationKind::WaveguidePort {
            face,
            modes: angles
                .iter()
                .map(|angle| Mode::Tem {
                    voltage: None,
                    current: None,
                    polarization: Polarization {
                        angle: (*angle).to_owned(),
                    },
                })
                .collect(),
            region: None,
            reference_impedance: None,
            reference_plane: None,
            direction: None,
        }
    }

    /// A discrete port at `z` with one TEM mode polarized along x and the
    /// default impedance.
    pub fn discrete_port_z(z: &str) -> Self {
        ExcitationKind::DiscretePort {
            position: Point::z(z.to_owned()),
            end: None,
            modes: vec![Mode::Tem {
                polarization: Polarization {
                    angle: "0".to_owned(),
                },
                voltage: None,
                current: None,
            }],
            impedance: None,
            load: None,
        }
    }

    /// A voltage source at `z` along x, of `voltage` and `pitch`.
    pub fn voltage_source_z(z: &str, voltage: &str, pitch: &str) -> Self {
        ExcitationKind::VoltageSource {
            position: Point::z(z.to_owned()),
            end: None,
            polarization: Polarization {
                angle: "0".to_owned(),
            },
            pitch: pitch.to_owned(),
            voltage: voltage.to_owned(),
        }
    }

    /// A current source at `z` along x, of `current` and `pitch`.
    pub fn current_source_z(z: &str, current: &str, pitch: &str) -> Self {
        ExcitationKind::CurrentSource {
            position: Point::z(z.to_owned()),
            end: None,
            polarization: Polarization {
                angle: "0".to_owned(),
            },
            pitch: pitch.to_owned(),
            current: current.to_owned(),
        }
    }

    /// A current density from `min` to `max` along z, along x.
    pub fn current_density_z(min: &str, max: &str, density: &str) -> Self {
        ExcitationKind::CurrentDensity {
            region: Region::z(min, max),
            polarization: Polarization {
                angle: "0".to_owned(),
            },
            density: density.to_owned(),
        }
    }

    /// A plane wave along z: forward (θ = 0) or backward (θ = 180), with
    /// polarization angle `psi`.
    pub fn plane_wave_z(forward: bool, psi: &str, amplitude: &str) -> Self {
        ExcitationKind::PlaneWave {
            direction: Direction {
                theta: if forward { "0" } else { "180" }.to_owned(),
                phi: "0".to_owned(),
            },
            polarization: Polarization {
                angle: psi.to_owned(),
            },
            amplitude: amplitude.to_owned(),
            ellipticity: None,
            reference_frequency: None,
        }
    }
}

/// One run of an excitation: a mode of a port, or a plane wave (mode 0),
/// in one copy of the copy nodes it is in. Results and S-matrices are
/// given per terminal.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Terminal {
    pub excitation: ExcitationId,
    /// The copy, numbered over every copy node that copies it, the
    /// outermost first and an array's first direction slowest; 0 when it
    /// is not copied.
    #[serde(default, skip_serializing_if = "is_zero_copy")]
    pub copy: u32,
    pub mode: usize,
}

fn is_zero_copy(copy: &u32) -> bool {
    *copy == 0
}

impl Terminal {
    pub fn new(excitation: ExcitationId, mode: usize) -> Self {
        Self {
            excitation,
            copy: 0,
            mode,
        }
    }

    pub fn of(excitation: ExcitationId, copy: u32, mode: usize) -> Self {
        Self {
            excitation,
            copy,
            mode,
        }
    }

    /// The excitation copy it is a mode of.
    pub fn source(&self) -> ExcitationCopy {
        ExcitationCopy {
            excitation: self.excitation,
            copy: self.copy,
        }
    }
}

impl std::fmt::Display for Terminal {
    /// `e0m1`, or `e0c5m1` in copy 5: the prefix of the terminal's
    /// datasets.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.copy {
            0 => write!(f, "e{}m{}", self.excitation, self.mode),
            copy => write!(f, "e{}c{copy}m{}", self.excitation, self.mode),
        }
    }
}

impl std::fmt::Display for ExcitationCopy {
    /// `3`, or `3c5` in copy 5: the prefix of its diagnostics.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.copy {
            0 => write!(f, "{}", self.excitation),
            copy => write!(f, "{}c{copy}", self.excitation),
        }
    }
}

/// One copy of an excitation; copy 0 when it is not copied.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ExcitationCopy {
    pub excitation: ExcitationId,
    #[serde(default, skip_serializing_if = "is_zero_copy")]
    pub copy: u32,
}

/// The unit vectors of a plane wave from its angles in radians: the
/// direction of travel k̂ and of the electric field
/// ê = cos ψ θ̂ + sin ψ φ̂, as `[x, y, z]`.
pub fn plane_wave_vectors(theta: f64, phi: f64, psi: f64) -> ([f64; 3], [f64; 3]) {
    let (st, ct) = theta.sin_cos();
    let (sp, cp) = phi.sin_cos();
    let (ss, cs) = psi.sin_cos();
    let k = [st * cp, st * sp, ct];
    let theta_hat = [ct * cp, ct * sp, -st];
    let phi_hat = [-sp, cp, 0.0];
    let e = std::array::from_fn(|i| cs * theta_hat[i] + ss * phi_hat[i]);
    (k, e)
}

/// A new excitation.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExcitationInput {
    pub name: String,
    /// Defaults to the built-in Gaussian signal.
    #[serde(default)]
    pub signal: Option<SignalId>,
    pub kind: ExcitationKind<String>,
    #[serde(flatten)]
    pub placing: Placing,
}

/// Changes to an excitation; absent fields are kept.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ExcitationPatch {
    pub name: Option<String>,
    pub signal: Option<SignalId>,
    pub kind: Option<ExcitationKind<String>>,
    #[serde(flatten)]
    pub placing: PlacingPatch,
}

/// An excitation as clients see it.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExcitationInfo {
    pub id: ExcitationId,
    pub name: String,
    pub signal: SignalId,
    pub kind: ExcitationKind<ExprInfo>,
    #[serde(flatten)]
    pub placing: Placing,
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Excitation {
    name: String,
    signal: SignalId,
    kind: ExcitationKind<ExprField>,
    #[serde(flatten)]
    placing: Placing,
}

impl Entity for Excitation {
    const KIND: &'static str = "excitation";

    fn name(&self) -> &str {
        &self.name
    }
}

impl Excitation {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn signal(&self) -> SignalId {
        self.signal
    }

    pub fn kind(&self) -> &ExcitationKind<ExprField> {
        &self.kind
    }

    pub fn placing(&self) -> &Placing {
        &self.placing
    }

    pub(crate) fn placing_mut(&mut self) -> &mut Placing {
        &mut self.placing
    }

    fn info(&self, id: ExcitationId, engine: &Engine) -> ExcitationInfo {
        ExcitationInfo {
            id,
            name: self.name.clone(),
            signal: self.signal,
            kind: field_infos(&self.kind, engine),
            placing: self.placing.clone(),
        }
    }
}

/// The project's excitations. Signal references are checked by the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Excitations {
    pub(crate) items: Collection<ExcitationId, Excitation>,
}

#[cfg(feature = "openapi")]
crate::data::collection::collection_schema!(Excitations, Excitation);

impl Excitations {
    pub fn get(&self, id: ExcitationId) -> Option<&Excitation> {
        self.items.get(id)
    }

    /// Every excitation, in id order.
    pub fn iter(&self) -> impl Iterator<Item = (ExcitationId, &Excitation)> {
        self.items.iter()
    }

    pub fn infos(&self, engine: &Engine) -> Vec<ExcitationInfo> {
        self.iter()
            .map(|(id, excitation)| excitation.info(id, engine))
            .collect()
    }

    pub fn info(&self, id: ExcitationId, engine: &Engine) -> Option<ExcitationInfo> {
        Some(self.get(id)?.info(id, engine))
    }

    /// Names of the excitations driven by `signal`, in id order.
    pub fn using_signal(&self, signal: SignalId) -> Vec<String> {
        self.iter()
            .filter(|(_, excitation)| excitation.signal == signal)
            .map(|(_, excitation)| excitation.name.clone())
            .collect()
    }

    /// Creates an excitation driven by `signal`, which the caller has checked.
    pub fn create(
        &mut self,
        name: &str,
        signal: SignalId,
        kind: ExcitationKind<String>,
        placing: Placing,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<(ExcitationId, ChangeSet), ProjectError> {
        let name = self.items.check_name(name, None)?;
        kind.check_shape(dimension)?;
        let (kind, changes) = create_fields(kind, engine)?;
        let id = self.items.push(Excitation {
            name,
            signal,
            kind,
            placing,
        });
        Ok((id, changes))
    }

    /// Applies a patch, all of it or nothing. The caller checks the signal.
    pub fn update(
        &mut self,
        id: ExcitationId,
        patch: ExcitationPatch,
        dimension: Dimension,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        if !self.items.contains(id) {
            return Err(ProjectError::ExcitationNotFound(id));
        }
        let name = patch
            .name
            .map(|name| self.items.check_name(&name, Some(id)))
            .transpose()?;
        if let Some(kind) = &patch.kind {
            kind.check_shape(dimension)?;
            check_fields(kind)?;
        }

        let excitation = self.items.get_mut(id).expect("checked");
        if let Some(name) = name {
            excitation.name = name;
        }
        if let Some(signal) = patch.signal {
            excitation.signal = signal;
        }
        excitation.placing = patch.placing.applied(&excitation.placing);
        Ok(match patch.kind {
            Some(kind) => replace_fields(&mut excitation.kind, kind, engine)?,
            None => ChangeSet::default(),
        })
    }

    pub fn delete(
        &mut self,
        id: ExcitationId,
        engine: &mut Engine,
    ) -> Result<ChangeSet, ProjectError> {
        let excitation = self
            .items
            .remove(id)
            .ok_or(ProjectError::ExcitationNotFound(id))?;
        Ok(delete_fields(&excitation.kind, engine))
    }

    pub(crate) fn expression_ids(&self) -> impl Iterator<Item = ExpressionId> + '_ {
        self.iter()
            .flat_map(|(_, excitation)| field_ids(&excitation.kind))
    }

    /// Each expression with the excitation that owns it: `excitation 'name'`.
    pub(crate) fn expression_owners(&self) -> impl Iterator<Item = (ExpressionId, String)> + '_ {
        self.iter().flat_map(|(_, excitation)| {
            let owner = format!("excitation '{}'", excitation.name);
            field_ids(&excitation.kind)
                .into_iter()
                .map(move |id| (id, owner.clone()))
        })
    }

    /// Every field with its spec.
    pub(crate) fn field_specs(&self) -> impl Iterator<Item = (ExprField, &'static FieldSpec)> + '_ {
        self.iter()
            .flat_map(|(_, excitation)| field_specs(&excitation.kind))
    }

    /// Checks loaded excitations: valid unique names. Signal references are
    /// checked by the project.
    pub(crate) fn validate(&self, dimension: Dimension) -> Result<(), String> {
        self.items.validate_names()?;
        for (_, excitation) in self.iter() {
            excitation
                .kind
                .check_shape(dimension)
                .map_err(|error| format!("excitation '{}': {error}", excitation.name))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(axes: &[(Axis, &str)]) -> Point<String> {
        let mut point = Point {
            anchor: None,
            x: None,
            y: None,
            z: None,
        };
        for (axis, value) in axes {
            let value = Some((*value).to_owned());
            match axis {
                Axis::X => point.x = value,
                Axis::Y => point.y = value,
                Axis::Z => point.z = value,
            }
        }
        point
    }

    fn port(
        face: Face,
        mode: Mode<String>,
        reference_impedance: Option<&str>,
    ) -> ExcitationKind<String> {
        ExcitationKind::WaveguidePort {
            face,
            region: None,
            modes: vec![mode],
            reference_impedance: reference_impedance.map(str::to_owned),
            reference_plane: None,
            direction: None,
        }
    }

    fn eigenmode(
        system: Option<System>,
        voltage: Option<ModeVoltage<String>>,
        current: Option<Region<String>>,
    ) -> Mode<String> {
        Mode::Eigenmode {
            system,
            number: 1,
            voltage,
            current,
        }
    }

    #[test]
    fn mode_paths_and_loops_are_checked() {
        let across_x = ModeVoltage {
            position: point(&[(Axis::X, "0")]),
            end: point(&[(Axis::X, "20")]),
        };
        let tm = Some(System::TmY);
        // In 2D: a path on tm_y, along the face.
        let fine = port(
            Face::ZMin,
            eigenmode(tm, Some(across_x.clone()), None),
            Some("50"),
        );
        fine.check_shape(Dimension::Two).unwrap();
        // Not on te_y, not as a loop, not along the normal.
        let te = port(
            Face::ZMin,
            eigenmode(Some(System::TeY), Some(across_x.clone()), None),
            None,
        );
        assert!(te.check_shape(Dimension::Two).is_err());
        let loop_2d = Region {
            min: point(&[(Axis::X, "0")]),
            max: point(&[(Axis::X, "20")]),
        };
        let looped = port(Face::ZMin, eigenmode(tm, None, Some(loop_2d)), None);
        assert!(looped.check_shape(Dimension::Two).is_err());
        let normal = ModeVoltage {
            position: point(&[(Axis::Z, "0")]),
            end: point(&[(Axis::Z, "20")]),
        };
        let along_normal = port(Face::ZMin, eigenmode(tm, Some(normal), None), None);
        assert!(along_normal.check_shape(Dimension::Two).is_err());
        // A reference impedance needs a path or loop on every mode.
        let bare = port(Face::ZMin, eigenmode(tm, None, None), Some("50"));
        assert!(matches!(
            bare.check_shape(Dimension::Two),
            Err(ProjectError::InvalidExcitation(_))
        ));

        // In 3D: a path and a loop with the face's two tangent axes.
        let path = ModeVoltage {
            position: point(&[(Axis::X, "15"), (Axis::Y, "12")]),
            end: point(&[(Axis::X, "22"), (Axis::Y, "12")]),
        };
        let ring = Region {
            min: point(&[(Axis::X, "7"), (Axis::Y, "7")]),
            max: point(&[(Axis::X, "17"), (Axis::Y, "17")]),
        };
        let both = port(
            Face::ZMax,
            eigenmode(None, Some(path.clone()), Some(ring)),
            Some("50"),
        );
        both.check_shape(Dimension::Three).unwrap();
        // On an x face the tangents are y and z.
        let wrong_face = port(Face::XMin, eigenmode(None, Some(path.clone()), None), None);
        assert!(matches!(
            wrong_face.check_shape(Dimension::Three),
            Err(ProjectError::DimensionMismatch(_))
        ));

        // Not in 1D, and not on a discrete port's modes.
        let tem = Mode::Tem {
            polarization: Polarization {
                angle: "0".to_owned(),
            },
            voltage: Some(ModeVoltage {
                position: Point::z("0".to_owned()),
                end: Point::z("1".to_owned()),
            }),
            current: None,
        };
        assert!(
            port(Face::ZMin, tem.clone(), None)
                .check_shape(Dimension::One)
                .is_err()
        );
        let discrete = ExcitationKind::DiscretePort {
            position: Point::z("0".to_owned()),
            end: None,
            modes: vec![tem],
            impedance: None,
            load: None,
        };
        assert!(discrete.check_shape(Dimension::One).is_err());
    }
}
