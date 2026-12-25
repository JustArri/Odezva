use serde::{Deserialize, Serialize};

pub mod anchors;
pub mod board;
pub mod capability;
pub mod collection;
pub mod contours;
pub mod copies;
pub mod domain;
pub mod drawn_board;
pub mod drawn_fill;
pub mod edge_bevels;
pub mod element;
pub mod error;
pub mod excitation;
pub mod facets;
pub mod field;
pub mod footprints;
pub mod geometry;
pub mod kicad;
pub mod kicad_export;
pub mod mask;
pub mod material;
pub mod material_map;
pub mod material_response;
pub mod mesh;
pub mod model;
pub mod netlist;
pub mod node;
pub mod object;
pub mod optimization;
pub mod order;
pub mod output;
pub mod part_model;
pub mod placing;
pub mod project;
pub mod regions;
pub mod rescale;
pub mod setting;
pub mod setup;
pub mod shapes;
pub mod signal;
pub mod stretches;
pub mod sweep;
pub mod swept;
pub mod table;
pub mod touchstone_block;
pub mod transform;
pub mod units;

pub use crate::Real;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct GlobalCoords {
    pub x: Real,
    pub y: Real,
    pub z: Real,
}

impl GlobalCoords {
    pub fn new(x: Real, y: Real, z: Real) -> Self {
        Self { x, y, z }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct LocalCoords {
    pub u: Real,
    pub v: Real,
    pub w: Real,
}

impl LocalCoords {
    pub fn new(u: Real, v: Real, w: Real) -> Self {
        Self { u, v, w }
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct SystemVars {
    pub time: Real,
    pub global_coords: GlobalCoords,
    pub local_coords: LocalCoords,
}

impl SystemVars {
    pub fn new(time: Real, global_coords: GlobalCoords, local_coords: LocalCoords) -> Self {
        Self {
            time,
            global_coords,
            local_coords,
        }
    }
}
