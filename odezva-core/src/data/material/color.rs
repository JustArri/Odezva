//! Material colors, for clients only. Every channel is an expression field
//! that may use `$t $x $y $z`, so a color can show how a material behaves;
//! no solver reads them. A color is written in one of several models and
//! drawn as RGBA, converted here so that every client draws the same.

use crate::{
    Real,
    data::field::{FieldSet, FieldSpec, Quantity},
    expressions::engine::{ExpressionValue, VariableDependencies},
};
use serde::{Deserialize, Serialize};

/// A material's color. Channels run from 0 to 1 and are clamped, except
/// hue, an angle in degrees that wraps. `F` is the field type, as for
/// [`super::MaterialKind`].
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MaterialColor<F> {
    Rgb {
        r: F,
        g: F,
        b: F,
        a: F,
    },
    /// Hue, saturation and value.
    Hsv {
        h: F,
        s: F,
        v: F,
        a: F,
    },
    /// Hue, saturation and lightness.
    Hsl {
        h: F,
        s: F,
        l: F,
        a: F,
    },
    /// One value from 0 to 1 along a color scale, to show a quantity.
    Scale {
        value: F,
        scale: ColorScale,
        a: F,
    },
}

/// A color scale for [`MaterialColor::Scale`], from 0 to 1.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorScale {
    /// Dark blue through green to yellow; perceptually uniform.
    Viridis,
    /// Black through purple and orange to pale yellow; perceptually uniform.
    Magma,
    /// Blue through gray to red, for values on either side of a middle.
    CoolWarm,
    Gray,
}

/// A material's preview color: how views draw the material, never read by
/// solvers. Unless `parametrized`, it is one constant color, its channels at
/// their preview values, and the variables they use are ignored.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewColor<F> {
    pub parametrized: bool,
    #[serde(flatten)]
    pub color: MaterialColor<F>,
}

/// A preview color in a request, not parametrized unless it says so.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewColorInput {
    #[serde(default)]
    pub parametrized: bool,
    #[serde(flatten)]
    pub color: ColorInput,
}

impl From<ColorInput> for PreviewColorInput {
    fn from(color: ColorInput) -> Self {
        Self {
            parametrized: false,
            color,
        }
    }
}

impl From<PreviewColorInput> for PreviewColor<String> {
    fn from(input: PreviewColorInput) -> Self {
        Self {
            parametrized: input.parametrized,
            color: input.color.into(),
        }
    }
}

impl<F> FieldSet<F> for PreviewColor<F> {
    type With<G> = PreviewColor<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        self.color.fields()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> PreviewColor<G> {
        PreviewColor {
            parametrized: self.parametrized,
            color: self.color.map(f),
        }
    }
}

impl PreviewColor<ExpressionValue> {
    /// The color views draw: varying channels become constants at their
    /// preview values unless the color is parametrized.
    pub fn resolved(self) -> MaterialColor<ExpressionValue> {
        if self.parametrized {
            return self.color;
        }
        self.color.map(&mut |_, value| match value {
            ExpressionValue::Varying { preview, .. } => ExpressionValue::Value { value: preview },
            other => other,
        })
    }
}

/// A color in a request: as [`MaterialColor`], with the opacity `a`
/// defaulting to 1.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ColorInput {
    Rgb {
        r: String,
        g: String,
        b: String,
        #[serde(default = "opaque")]
        a: String,
    },
    Hsv {
        h: String,
        s: String,
        v: String,
        #[serde(default = "opaque")]
        a: String,
    },
    Hsl {
        h: String,
        s: String,
        l: String,
        #[serde(default = "opaque")]
        a: String,
    },
    Scale {
        value: String,
        scale: ColorScale,
        #[serde(default = "opaque")]
        a: String,
    },
}

fn opaque() -> String {
    "1".to_owned()
}

impl ColorInput {
    /// A constant RGB color from bytes.
    pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        let channel = |value: u8| {
            let text = format!("{:.3}", f64::from(value) / 255.0);
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        ColorInput::Rgb {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a: channel(a),
        }
    }

    pub fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    /// A default color for the `index`-th new material.
    pub(super) fn for_new(index: usize) -> Self {
        const PALETTE: [(u8, u8, u8); 8] = [
            (0x4e, 0x79, 0xa7),
            (0xf2, 0x8e, 0x2b),
            (0x59, 0xa1, 0x4f),
            (0xe1, 0x57, 0x59),
            (0x76, 0xb7, 0xb2),
            (0xed, 0xc9, 0x48),
            (0xb0, 0x7a, 0xa1),
            (0x9c, 0x75, 0x5f),
        ];
        let (r, g, b) = PALETTE[index % PALETTE.len()];
        Self::rgb(r, g, b)
    }
}

impl From<ColorInput> for MaterialColor<String> {
    fn from(input: ColorInput) -> Self {
        match input {
            ColorInput::Rgb { r, g, b, a } => MaterialColor::Rgb { r, g, b, a },
            ColorInput::Hsv { h, s, v, a } => MaterialColor::Hsv { h, s, v, a },
            ColorInput::Hsl { h, s, l, a } => MaterialColor::Hsl { h, s, l, a },
            ColorInput::Scale { value, scale, a } => MaterialColor::Scale { value, scale, a },
        }
    }
}

const fn channel(name: &'static str) -> FieldSpec {
    FieldSpec::varying(name, Quantity::Dimensionless, VariableDependencies::ALL)
}

static RED: FieldSpec = channel("r");
static GREEN: FieldSpec = channel("g");
static BLUE: FieldSpec = channel("b");
static ALPHA: FieldSpec = channel("a");
static HUE: FieldSpec = FieldSpec::varying("h", Quantity::Angle, VariableDependencies::ALL);
static SATURATION: FieldSpec = channel("s");
static VALUE: FieldSpec = channel("v");
static LIGHTNESS: FieldSpec = channel("l");
static SCALE_VALUE: FieldSpec = channel("value");

/// Whether a channel wraps (hue) rather than being clamped to 0–1.
pub(crate) fn wraps(spec: &FieldSpec) -> bool {
    spec.quantity == Quantity::Angle
}

impl<F> FieldSet<F> for MaterialColor<F> {
    type With<G> = MaterialColor<G>;

    fn fields(&self) -> Vec<(String, &'static FieldSpec, &F)> {
        let fields: Vec<(&'static FieldSpec, &F)> = match self {
            MaterialColor::Rgb { r, g, b, a } => {
                vec![(&RED, r), (&GREEN, g), (&BLUE, b), (&ALPHA, a)]
            }
            MaterialColor::Hsv { h, s, v, a } => {
                vec![(&HUE, h), (&SATURATION, s), (&VALUE, v), (&ALPHA, a)]
            }
            MaterialColor::Hsl { h, s, l, a } => {
                vec![(&HUE, h), (&SATURATION, s), (&LIGHTNESS, l), (&ALPHA, a)]
            }
            MaterialColor::Scale { value, a, .. } => vec![(&SCALE_VALUE, value), (&ALPHA, a)],
        };
        fields
            .into_iter()
            .map(|(spec, field)| (spec.name.to_owned(), spec, field))
            .collect()
    }

    fn map<G>(self, f: &mut impl FnMut(&'static FieldSpec, F) -> G) -> MaterialColor<G> {
        match self {
            MaterialColor::Rgb { r, g, b, a } => MaterialColor::Rgb {
                r: f(&RED, r),
                g: f(&GREEN, g),
                b: f(&BLUE, b),
                a: f(&ALPHA, a),
            },
            MaterialColor::Hsv { h, s, v, a } => MaterialColor::Hsv {
                h: f(&HUE, h),
                s: f(&SATURATION, s),
                v: f(&VALUE, v),
                a: f(&ALPHA, a),
            },
            MaterialColor::Hsl { h, s, l, a } => MaterialColor::Hsl {
                h: f(&HUE, h),
                s: f(&SATURATION, s),
                l: f(&LIGHTNESS, l),
                a: f(&ALPHA, a),
            },
            MaterialColor::Scale { value, scale, a } => MaterialColor::Scale {
                value: f(&SCALE_VALUE, value),
                scale,
                a: f(&ALPHA, a),
            },
        }
    }
}

/// A color as drawn: bytes, alpha not premultiplied.
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl MaterialColor<Real> {
    /// The color as drawn, from channel values in SI (hue in radians).
    pub fn rgba(&self) -> Rgba {
        let unit = |value: Real| match value.is_nan() {
            true => 0.0,
            false => value.clamp(0.0, 1.0),
        };
        let (r, g, b, a) = match *self {
            MaterialColor::Rgb { r, g, b, a } => (unit(r), unit(g), unit(b), a),
            MaterialColor::Hsv { h, s, v, a } => {
                let (r, g, b) = hsv(h, unit(s), unit(v));
                (r, g, b, a)
            }
            MaterialColor::Hsl { h, s, l, a } => {
                let (s, l) = (unit(s), unit(l));
                let v = l + s * l.min(1.0 - l);
                let s = match v > 0.0 {
                    true => 2.0 * (1.0 - l / v),
                    false => 0.0,
                };
                let (r, g, b) = hsv(h, s, v);
                (r, g, b, a)
            }
            MaterialColor::Scale { value, scale, a } => {
                let (r, g, b) = scale.at(unit(value));
                (r, g, b, a)
            }
        };
        let byte = |value: Real| (unit(value) * 255.0).round() as u8;
        Rgba {
            r: byte(r),
            g: byte(g),
            b: byte(b),
            a: byte(a),
        }
    }
}

impl MaterialColor<ExpressionValue> {
    /// The color drawn before the color is sampled: varying channels at
    /// their preview values, and channels without a value at 0 (opacity 1).
    pub fn preview(&self) -> Rgba {
        let value = |spec: &FieldSpec, value: ExpressionValue| match value {
            ExpressionValue::Value { value } => value,
            ExpressionValue::Varying { preview, .. } => preview,
            _ if spec.name == "a" => 1.0,
            _ => 0.0,
        };
        self.clone()
            .map(&mut |spec, field| value(spec, field))
            .rgba()
    }

    /// Whether any channel depends on a variable.
    pub fn varies(&self) -> bool {
        self.fields()
            .iter()
            .any(|(_, _, value)| matches!(value, ExpressionValue::Varying { .. }))
    }
}

/// RGB from hue (radians, wrapping), saturation and value, all but hue 0–1.
fn hsv(hue: Real, saturation: Real, value: Real) -> (Real, Real, Real) {
    let hue = match hue.is_finite() {
        true => hue.to_degrees().rem_euclid(360.0) / 60.0,
        false => 0.0,
    };
    let channel = |n: Real| {
        let k = (n + hue) % 6.0;
        value - value * saturation * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    (channel(5.0), channel(3.0), channel(1.0))
}

impl ColorScale {
    /// Evenly spaced stops from 0 to 1, interpolated linearly in sRGB.
    fn stops(self) -> &'static [u32] {
        match self {
            ColorScale::Viridis => &[
                0x440154, 0x472d7b, 0x3b528b, 0x2c728e, 0x21918c, 0x28ae80, 0x5ec962, 0xaddc30,
                0xfde725,
            ],
            ColorScale::Magma => &[
                0x000004, 0x1c1044, 0x4f127b, 0x812581, 0xb5367a, 0xe55964, 0xfb8761, 0xfec287,
                0xfcfdbf,
            ],
            ColorScale::CoolWarm => &[
                0x3b4cc0, 0x6282ea, 0x8db0fe, 0xb8d0f9, 0xdddcdc, 0xf5c4ad, 0xf49a7b, 0xdc5d4a,
                0xb40426,
            ],
            ColorScale::Gray => &[0x000000, 0xffffff],
        }
    }

    /// The color at `value`, 0 to 1.
    pub fn at(self, value: Real) -> (Real, Real, Real) {
        let stops = self.stops();
        let position = value.clamp(0.0, 1.0) * (stops.len() - 1) as Real;
        let index = (position.floor() as usize).min(stops.len() - 2);
        let fraction = position - index as Real;
        let channel = |stop: u32, shift: u32| Real::from((stop >> shift) & 0xff) / 255.0;
        let mix = |shift: u32| {
            let (low, high) = (
                channel(stops[index], shift),
                channel(stops[index + 1], shift),
            );
            low + (high - low) * fraction
        };
        (mix(16), mix(8), mix(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn rgba(color: MaterialColor<Real>) -> [u8; 4] {
        let Rgba { r, g, b, a } = color.rgba();
        [r, g, b, a]
    }

    #[test]
    fn every_model_converts_to_bytes() {
        let rgb = MaterialColor::Rgb {
            r: 1.0,
            g: 0.5,
            b: -1.0,
            a: 2.0,
        };
        assert_eq!(rgba(rgb), [255, 128, 0, 255]);

        // Hue wraps: 480° is 120°, green.
        let hsv = |h: Real, s, v| MaterialColor::Hsv { h, s, v, a: 1.0 };
        assert_eq!(rgba(hsv(0.0, 1.0, 1.0)), [255, 0, 0, 255]);
        assert_eq!(rgba(hsv(480f64.to_radians(), 1.0, 1.0)), [0, 255, 0, 255]);
        assert_eq!(rgba(hsv(-PI / 3.0, 1.0, 0.5)), [128, 0, 128, 255]);
        assert_eq!(rgba(hsv(1.0, 0.0, 0.25)), [64, 64, 64, 255]);

        let hsl = |h: Real, s, l| MaterialColor::Hsl { h, s, l, a: 0.5 };
        assert_eq!(rgba(hsl(240f64.to_radians(), 1.0, 0.5)), [0, 0, 255, 128]);
        assert_eq!(rgba(hsl(0.0, 1.0, 1.0)), [255, 255, 255, 128]);
        assert_eq!(rgba(hsl(0.0, 0.0, 0.0)), [0, 0, 0, 128]);

        let scale = |value, scale| MaterialColor::Scale {
            value,
            scale,
            a: 1.0,
        };
        assert_eq!(
            rgba(scale(0.0, ColorScale::Viridis)),
            [0x44, 0x01, 0x54, 255]
        );
        assert_eq!(
            rgba(scale(1.5, ColorScale::Viridis)),
            [0xfd, 0xe7, 0x25, 255]
        );
        assert_eq!(rgba(scale(0.5, ColorScale::Gray)), [128, 128, 128, 255]);
        assert_eq!(rgba(scale(Real::NAN, ColorScale::Magma)), [0, 0, 4, 255]);
    }
}
