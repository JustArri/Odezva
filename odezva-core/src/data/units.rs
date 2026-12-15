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
}

fn default_inductance() -> InductanceUnit {
    InductanceUnit::Nanohenry
}

fn default_capacitance() -> CapacitanceUnit {
    CapacitanceUnit::Picofarad
}

impl Default for Units {
    fn default() -> Self {
        Self {
            length: LengthUnit::Millimeter,
            frequency: FrequencyUnit::Gigahertz,
            time: TimeUnit::Nanosecond,
            inductance: default_inductance(),
            capacitance: default_capacitance(),
        }
    }
}

impl Units {
    /// SI units: meter, hertz, second, henry, farad.
    pub const SI: Self = Self {
        length: LengthUnit::Meter,
        frequency: FrequencyUnit::Hertz,
        time: TimeUnit::Second,
        inductance: InductanceUnit::Henry,
        capacitance: CapacitanceUnit::Farad,
    };

    /// The factor that converts a value of `quantity` in these units to SI.
    pub fn si_factor(&self, quantity: Quantity) -> Real {
        match quantity {
            Quantity::Length => self.length.si_factor(),
            Quantity::Frequency => self.frequency.si_factor(),
            Quantity::Time => self.time.si_factor(),
            Quantity::Inductance => self.inductance.si_factor(),
            Quantity::Capacitance => self.capacitance.si_factor(),
            Quantity::Dimensionless
            | Quantity::Conductivity
            | Quantity::MagneticConductivity
            | Quantity::ElectricField
            | Quantity::Impedance
            | Quantity::Voltage
            | Quantity::Current => 1.0,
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

#[cfg(test)]
mod tests {
    use super::*;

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
                "capacitance": "pF"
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
    }
}
