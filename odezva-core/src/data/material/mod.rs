use crate::data::material::normal::NormalMaterial;
use serde::{Deserialize, Serialize};

pub mod normal;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MaterialColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl MaterialColor {
    pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }
}

impl From<u32> for MaterialColor {
    fn from(value: u32) -> Self {
        Self {
            r: (value & 0xFF) as u8,
            g: ((value >> 8) & 0xFF) as u8,
            b: ((value >> 16) & 0xFF) as u8,
            a: ((value >> 24) & 0xFF) as u8,
        }
    }
}

impl From<MaterialColor> for u32 {
    fn from(value: MaterialColor) -> Self {
        (value.r as u32)
            | ((value.g as u32) << 8)
            | ((value.b as u32) << 16)
            | ((value.a as u32) << 24)
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Material {
    pub name: String,
    pub color: MaterialColor,

    #[serde(flatten)]
    pub kind: MaterialKind,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "type", content = "data")]
pub enum MaterialKind {
    Normal(NormalMaterial),
}
