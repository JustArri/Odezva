use crate::data::{Real, field::Quantity};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct Interval<T> {
    pub start: T,
    pub end: T,
}

impl<T> Interval<T> {
    pub fn new(start: T, end: T) -> Self {
        Self { start, end }
    }
}

impl Interval<Real> {
    pub fn is_finite(&self) -> bool {
        self.start.is_finite() && self.end.is_finite()
    }

    pub fn is_non_negative(&self) -> bool {
        self.start <= self.end
    }

    pub fn is_positive(&self) -> bool {
        self.start < self.end
    }

    pub fn is_finite_and_positive(&self) -> bool {
        self.is_finite() && self.is_positive()
    }

    pub fn length(&self) -> Real {
        self.end - self.start
    }
}

impl<T> From<Interval<T>> for (T, T) {
    fn from(value: Interval<T>) -> Self {
        (value.start, value.end)
    }
}

impl<T> From<(T, T)> for Interval<T> {
    fn from(value: (T, T)) -> Self {
        Self {
            start: value.0,
            end: value.1,
        }
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Frequency(pub Real);

impl Frequency {
    pub fn is_finite_nonnegative(&self) -> bool {
        self.0.is_finite() && self.0 >= 0.0
    }
}

impl From<Frequency> for Real {
    fn from(value: Frequency) -> Self {
        value.0
    }
}

impl From<Real> for Frequency {
    fn from(value: Real) -> Self {
        Self(value)
    }
}

#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Length(pub Real);

impl From<Length> for Real {
    fn from(value: Length) -> Self {
        value.0
    }
}

impl From<Real> for Length {
    fn from(value: Real) -> Self {
        Self(value)
    }
}

/// Display units of a project. Expressions are written in these units, and so
/// are the application variables `$x`, `$y`, `$z` and `$t`; the model converts
/// values to SI. Changing a unit does not rescale stored numbers: it changes
/// what they mean.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Units {
    pub length: LengthUnit,
    pub frequency: FrequencyUnit,
    pub time: TimeUnit,
    #[serde(default = "default_inductance")]
    pub inductance: InductanceUnit,
    #[serde(default = "default_capacitance")]
    pub capacitance: CapacitanceUnit,
    /// Of resistances and impedances.
    #[serde(default = "default_resistance")]
    pub resistance: ResistanceUnit,
    #[serde(default = "default_voltage")]
    pub voltage: VoltageUnit,
    #[serde(default = "default_current")]
    pub current: CurrentUnit,
    #[serde(default = "default_conductivity")]
    pub conductivity: ConductivityUnit,
    #[serde(default = "default_magnetic_conductivity")]
    pub magnetic_conductivity: MagneticConductivityUnit,
    #[serde(default = "default_electric_field")]
    pub electric_field: ElectricFieldUnit,
    #[serde(default = "default_conductance")]
    pub conductance: ConductanceUnit,
}

fn default_inductance() -> InductanceUnit {
    InductanceUnit::Nanohenry
}

fn default_capacitance() -> CapacitanceUnit {
    CapacitanceUnit::Picofarad
}

fn default_resistance() -> ResistanceUnit {
    ResistanceUnit::Ohm
}

fn default_voltage() -> VoltageUnit {
    VoltageUnit::Volt
}

fn default_current() -> CurrentUnit {
    CurrentUnit::Ampere
}

fn default_conductivity() -> ConductivityUnit {
    ConductivityUnit::SiemensPerMeter
}

fn default_magnetic_conductivity() -> MagneticConductivityUnit {
    MagneticConductivityUnit::OhmPerMeter
}

fn default_electric_field() -> ElectricFieldUnit {
    ElectricFieldUnit::VoltPerMeter
}

fn default_conductance() -> ConductanceUnit {
    ConductanceUnit::Siemens
}

impl Default for Units {
    fn default() -> Self {
        Self {
            length: LengthUnit::Millimeter,
            frequency: FrequencyUnit::Gigahertz,
            time: TimeUnit::Nanosecond,
            inductance: default_inductance(),
            capacitance: default_capacitance(),
            resistance: default_resistance(),
            voltage: default_voltage(),
            current: default_current(),
            conductivity: default_conductivity(),
            magnetic_conductivity: default_magnetic_conductivity(),
            electric_field: default_electric_field(),
            conductance: default_conductance(),
        }
    }
}

impl Units {
    /// SI units: meter, hertz, second, henry, farad, ohm, volt, ampere,
    /// S/m, Ω/m, V/m and siemens.
    pub const SI: Self = Self {
        length: LengthUnit::Meter,
        frequency: FrequencyUnit::Hertz,
        time: TimeUnit::Second,
        inductance: InductanceUnit::Henry,
        capacitance: CapacitanceUnit::Farad,
        resistance: ResistanceUnit::Ohm,
        voltage: VoltageUnit::Volt,
        current: CurrentUnit::Ampere,
        conductivity: ConductivityUnit::SiemensPerMeter,
        magnetic_conductivity: MagneticConductivityUnit::OhmPerMeter,
        electric_field: ElectricFieldUnit::VoltPerMeter,
        conductance: ConductanceUnit::Siemens,
    };

    /// The factor that converts a value of `quantity` in these units to SI.
    pub fn si_factor(&self, quantity: Quantity) -> Real {
        match quantity {
            Quantity::Length => self.length.si_factor(),
            Quantity::Frequency => self.frequency.si_factor(),
            Quantity::Time => self.time.si_factor(),
            Quantity::Inductance => self.inductance.si_factor(),
            Quantity::Capacitance => self.capacitance.si_factor(),
            Quantity::Impedance => self.resistance.si_factor(),
            Quantity::Voltage => self.voltage.si_factor(),
            Quantity::Current => self.current.si_factor(),
            Quantity::Conductivity => self.conductivity.si_factor(),
            Quantity::MagneticConductivity => self.magnetic_conductivity.si_factor(),
            Quantity::ElectricField => self.electric_field.si_factor(),
            Quantity::Conductance => self.conductance.si_factor(),
            Quantity::Dimensionless | Quantity::Temperature | Quantity::CurrentDensity => 1.0,
            Quantity::Angle => std::f64::consts::PI / 180.0,
        }
    }
}

// `$serde` is a `tt`: a `literal` fragment reaches derives wrapped in an
// invisible group, which utoipa does not read as a rename, so the OpenAPI
// schema showed the variant names instead of the symbols.
macro_rules! unit_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = ($serde:tt, $symbol:literal, $factor:expr)),+ $(,)? }) => {
        $(#[$meta])*
        #[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $serde)] $variant,)+
        }

        impl $name {
            /// The factor that converts a value in this unit to SI.
            pub fn si_factor(self) -> Real {
                match self {
                    $(Self::$variant => $factor,)+
                }
            }

            /// The unit's symbol, for example `mm`.
            pub fn symbol(self) -> &'static str {
                match self {
                    $(Self::$variant => $symbol,)+
                }
            }
        }
    };
}

unit_enum!(
    /// Length unit. Serialized by its ASCII symbol (`um` for µm).
    LengthUnit {
        Meter = ("m", "m", 1.0),
        Centimeter = ("cm", "cm", 1e-2),
        Millimeter = ("mm", "mm", 1e-3),
        Micrometer = ("um", "µm", 1e-6),
        Nanometer = ("nm", "nm", 1e-9),
    }
);

unit_enum!(
    /// Frequency unit, serialized by its symbol.
    FrequencyUnit {
        Hertz = ("Hz", "Hz", 1.0),
        Kilohertz = ("kHz", "kHz", 1e3),
        Megahertz = ("MHz", "MHz", 1e6),
        Gigahertz = ("GHz", "GHz", 1e9),
        Terahertz = ("THz", "THz", 1e12),
    }
);

unit_enum!(
    /// Time unit. Serialized by its ASCII symbol (`us` for µs).
    TimeUnit {
        Second = ("s", "s", 1.0),
        Millisecond = ("ms", "ms", 1e-3),
        Microsecond = ("us", "µs", 1e-6),
        Nanosecond = ("ns", "ns", 1e-9),
        Picosecond = ("ps", "ps", 1e-12),
        Femtosecond = ("fs", "fs", 1e-15),
    }
);

unit_enum!(
    /// Inductance unit. Serialized by its ASCII symbol (`uH` for µH).
    InductanceUnit {
        Henry = ("H", "H", 1.0),
        Millihenry = ("mH", "mH", 1e-3),
        Microhenry = ("uH", "µH", 1e-6),
        Nanohenry = ("nH", "nH", 1e-9),
        Picohenry = ("pH", "pH", 1e-12),
    }
);

unit_enum!(
    /// Capacitance unit. Serialized by its ASCII symbol (`uF` for µF).
    CapacitanceUnit {
        Farad = ("F", "F", 1.0),
        Millifarad = ("mF", "mF", 1e-3),
        Microfarad = ("uF", "µF", 1e-6),
        Nanofarad = ("nF", "nF", 1e-9),
        Picofarad = ("pF", "pF", 1e-12),
        Femtofarad = ("fF", "fF", 1e-15),
    }
);

unit_enum!(
    /// Resistance and impedance unit, serialized by its ASCII name (`Ohm`
    /// for Ω).
    ResistanceUnit {
        Megaohm = ("MOhm", "MΩ", 1e6),
        Kiloohm = ("kOhm", "kΩ", 1e3),
        Ohm = ("Ohm", "Ω", 1.0),
        Milliohm = ("mOhm", "mΩ", 1e-3),
    }
);

unit_enum!(
    /// Voltage unit. Serialized by its ASCII symbol (`uV` for µV).
    VoltageUnit {
        Kilovolt = ("kV", "kV", 1e3),
        Volt = ("V", "V", 1.0),
        Millivolt = ("mV", "mV", 1e-3),
        Microvolt = ("uV", "µV", 1e-6),
    }
);

unit_enum!(
    /// Current unit. Serialized by its ASCII symbol (`uA` for µA).
    CurrentUnit {
        Ampere = ("A", "A", 1.0),
        Milliampere = ("mA", "mA", 1e-3),
        Microampere = ("uA", "µA", 1e-6),
        Nanoampere = ("nA", "nA", 1e-9),
        Picoampere = ("pA", "pA", 1e-12),
        Femtoampere = ("fA", "fA", 1e-15),
    }
);

unit_enum!(
    /// Electric conductivity unit. Serialized by its ASCII symbol (`uS/m`
    /// for µS/m).
    ConductivityUnit {
        MegasiemensPerMeter = ("MS/m", "MS/m", 1e6),
        KilosiemensPerMeter = ("kS/m", "kS/m", 1e3),
        SiemensPerMeter = ("S/m", "S/m", 1.0),
        MillisiemensPerMeter = ("mS/m", "mS/m", 1e-3),
        MicrosiemensPerMeter = ("uS/m", "µS/m", 1e-6),
    }
);

unit_enum!(
    /// Magnetic conductivity unit, serialized by its ASCII name (`Ohm/m`
    /// for Ω/m).
    MagneticConductivityUnit {
        MegaohmPerMeter = ("MOhm/m", "MΩ/m", 1e6),
        KiloohmPerMeter = ("kOhm/m", "kΩ/m", 1e3),
        OhmPerMeter = ("Ohm/m", "Ω/m", 1.0),
        MilliohmPerMeter = ("mOhm/m", "mΩ/m", 1e-3),
    }
);

unit_enum!(
    /// Electric field unit. Serialized by its ASCII symbol (`uV/m` for
    /// µV/m).
    ElectricFieldUnit {
        MegavoltPerMeter = ("MV/m", "MV/m", 1e6),
        KilovoltPerMeter = ("kV/m", "kV/m", 1e3),
        VoltPerMeter = ("V/m", "V/m", 1.0),
        MillivoltPerMeter = ("mV/m", "mV/m", 1e-3),
        MicrovoltPerMeter = ("uV/m", "µV/m", 1e-6),
    }
);

unit_enum!(
    /// Conductance unit. Serialized by its ASCII symbol (`uS` for µS).
    ConductanceUnit {
        Kilosiemens = ("kS", "kS", 1e3),
        Siemens = ("S", "S", 1.0),
        Millisiemens = ("mS", "mS", 1e-3),
        Microsiemens = ("uS", "µS", 1e-6),
        Nanosiemens = ("nS", "nS", 1e-9),
        Picosiemens = ("pS", "pS", 1e-12),
    }
);

/// A length in meters as messages give it, with an SI prefix and at most
/// three decimals: `1.752 mm`, `875.758 µm`, `0 m`.
pub fn length_text(meters: Real) -> String {
    if meters == 0.0 || !meters.is_finite() {
        return format!("{meters} m");
    }
    let prefixes = ["p", "n", "µ", "m", ""];
    let power = ((meters.abs().log10() / 3.0).floor() as i32).clamp(-4, 0);
    let text = format!("{:.3}", meters / 10f64.powi(3 * power));
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {}m", prefixes[(power + 4) as usize])
}

/// A frequency in hertz as messages give it, with an SI prefix and at
/// most three decimals: `2.35 GHz`, `50 MHz`.
pub fn frequency_text(hertz: Real) -> String {
    if hertz == 0.0 || !hertz.is_finite() {
        return format!("{hertz} Hz");
    }
    let prefixes = ["", "k", "M", "G", "T"];
    let power = ((hertz.abs().log10() / 3.0).floor() as i32).clamp(0, 4);
    let text = format!("{:.3}", hertz / 10f64.powi(3 * power));
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text} {}Hz", prefixes[power as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequencies_read_with_a_prefix() {
        assert_eq!(frequency_text(2.35e9), "2.35 GHz");
        assert_eq!(frequency_text(5e7), "50 MHz");
        assert_eq!(frequency_text(12.0), "12 Hz");
    }

    #[test]
    fn lengths_read_with_a_prefix() {
        assert_eq!(length_text(0.0), "0 m");
        assert_eq!(length_text(1.75152e-3), "1.752 mm");
        assert_eq!(length_text(-0.0008757581049132189), "-875.758 µm");
        assert_eq!(length_text(2.5), "2.5 m");
        assert_eq!(length_text(1234.0), "1234 m");
        assert_eq!(length_text(3e-9), "3 nm");
    }

    #[test]
    fn units_convert_quantities_to_si() {
        let units = Units::default();
        assert_eq!(units.si_factor(Quantity::Length), 1e-3);
        assert_eq!(units.si_factor(Quantity::Frequency), 1e9);
        assert_eq!(units.si_factor(Quantity::Time), 1e-9);
        assert_eq!(units.si_factor(Quantity::Conductivity), 1.0);
        assert_eq!(Units::SI.si_factor(Quantity::Length), 1.0);
        assert_eq!(LengthUnit::Micrometer.symbol(), "µm");
    }

    #[test]
    fn units_serialize_by_symbol() {
        let json = serde_json::to_value(Units::default()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "length": "mm",
                "frequency": "GHz",
                "time": "ns",
                "inductance": "nH",
                "capacitance": "pF",
                "resistance": "Ohm",
                "voltage": "V",
                "current": "A",
                "conductivity": "S/m",
                "magnetic_conductivity": "Ohm/m",
                "electric_field": "V/m",
                "conductance": "S"
            })
        );
        let units: Units = serde_json::from_value(
            serde_json::json!({ "length": "um", "frequency": "THz", "time": "fs" }),
        )
        .unwrap();
        assert_eq!(units.length, LengthUnit::Micrometer);
        // Files from before elements load with the default units.
        assert_eq!(units.inductance, InductanceUnit::Nanohenry);
        assert_eq!(units.capacitance, CapacitanceUnit::Picofarad);
        assert_eq!(units.si_factor(Quantity::Capacitance), 1e-12);
        assert_eq!(units.resistance, ResistanceUnit::Ohm);
        assert_eq!(units.voltage, VoltageUnit::Volt);
        assert_eq!(units.current, CurrentUnit::Ampere);

        let units: Units = serde_json::from_value(serde_json::json!({
            "length": "mm", "frequency": "GHz", "time": "ns",
            "resistance": "kOhm", "voltage": "mV", "current": "uA",
            "conductivity": "MS/m", "magnetic_conductivity": "kOhm/m", "electric_field": "kV/m",
            "conductance": "mS"
        }))
        .unwrap();
        assert_eq!(units.si_factor(Quantity::Impedance), 1e3);
        assert_eq!(units.si_factor(Quantity::Voltage), 1e-3);
        assert_eq!(units.si_factor(Quantity::Current), 1e-6);
        assert_eq!(units.si_factor(Quantity::Conductivity), 1e6);
        assert_eq!(units.si_factor(Quantity::MagneticConductivity), 1e3);
        assert_eq!(units.si_factor(Quantity::ElectricField), 1e3);
        assert_eq!(units.si_factor(Quantity::Conductance), 1e-3);
        assert_eq!(ResistanceUnit::Kiloohm.symbol(), "kΩ");
    }
}
