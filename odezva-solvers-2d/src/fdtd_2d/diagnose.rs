//! What the 2D FDTD can tell about its own runs: the mesh and how the
//! energy decayed.

use super::{
    medium::{C_0, Materials},
    space::Space,
};
use crate::{
    data::{capability::DiagnosticSpec, excitation::Terminal},
    jobs::results::{Array, ArrayData, DiagnosticResult},
};

pub(super) const MESH: &str = "mesh";
pub(super) const ENERGY: &str = "energy";

pub(super) fn specs() -> Vec<DiagnosticSpec> {
    vec![
        DiagnosticSpec::new(
            MESH,
            "Mesh",
            false,
            "small",
            "The mesh lines along x and z, cell sizes, cells per wavelength at the highest \
             frequency, and the time step.",
        ),
        DiagnosticSpec::new(
            ENERGY,
            "Energy",
            true,
            "small",
            "The electromagnetic energy in the domain over time, its level below the peak, and \
             why the run stopped.",
        ),
    ]
}

/// The mesh with the PML: lines, cell sizes and, per cell, the cells per
/// shortest wavelength at `max_frequency` across its longer side.
pub(super) fn mesh(
    space: &Space,
    materials: &Materials,
    max_frequency: f64,
) -> DiagnosticResult<Array> {
    let (x, z) = (&space.x, &space.z);
    let (cx, cz) = (x.h.len(), z.h.len());
    let cell_x: Vec<f64> = (0..cx).map(|c| x.center(c)).collect();
    let cell_z: Vec<f64> = (0..cz).map(|c| z.center(c)).collect();
    let mut per_wavelength = vec![f64::INFINITY; cx * cz];
    let mut fewest = f64::INFINITY;
    for i in 0..cx {
        for k in 0..cz {
            let medium = &materials.list[materials.at(x.clamp(cell_x[i]), z.clamp(cell_z[k]))];
            let index = medium.index();
            if index <= 0.0 {
                continue;
            }
            let value = C_0 / (max_frequency * index) / x.h[i].max(z.h[k]);
            per_wavelength[i * cz + k] = value;
            let inside = (x.first..x.last).contains(&i) && (z.first..z.last).contains(&k);
            if inside {
                fewest = fewest.min(value);
            }
        }
    }
    let smallest = |h: &[f64]| h.iter().copied().fold(f64::INFINITY, f64::min);
    let courant = space.dt * C_0 * (smallest(&x.h).powi(-2) + smallest(&z.h).powi(-2)).sqrt();
    DiagnosticResult::new(MESH, "Mesh", None)
        .number("dt", space.dt, "s")
        .number("courant", courant, "")
        .number("nodes", (x.len() * z.len()) as f64, "")
        .number("cells", (cx * cz) as f64, "")
        .number("lines_x", x.len() as f64, "")
        .number("lines_z", z.len() as f64, "")
        .number("extent_x_start", x.nodes[x.first], "m")
        .number("extent_x_end", x.nodes[x.last], "m")
        .number("extent_start", z.nodes[z.first], "m")
        .number("extent_end", z.nodes[z.last], "m")
        .number("fewest_cells_per_wavelength", fewest, "")
        .number("max_frequency", max_frequency, "Hz")
        .array("x", Array::real("m", x.nodes.clone()), &[])
        .array("z", Array::real("m", z.nodes.clone()), &[])
        .array("cell_x", Array::real("m", cell_x), &[])
        .array("cell_z", Array::real("m", cell_z), &[])
        .array("cell_size_x", Array::real("m", x.h.clone()), &["cell_x"])
        .array("cell_size_z", Array::real("m", z.h.clone()), &["cell_z"])
        .array(
            "cells_per_wavelength",
            Array::new(vec![cx, cz], "", ArrayData::Real(per_wavelength)),
            &["cell_x", "cell_z"],
        )
}

#[derive(Default)]
pub(super) struct EnergySeries {
    times: Vec<f64>,
    energies: Vec<f64>,
}

impl EnergySeries {
    pub fn record(&mut self, time: f64, energy: f64) {
        self.times.push(time);
        self.energies.push(energy);
    }

    pub fn finish(
        self,
        terminal: Option<Terminal>,
        stop: &str,
        steps: usize,
    ) -> DiagnosticResult<Array> {
        let peak = self.energies.iter().copied().fold(0.0, f64::max);
        let levels: Vec<f64> = self
            .energies
            .iter()
            .map(|&energy| match peak > 0.0 && energy > 0.0 {
                true => 10.0 * (energy / peak).log10(),
                false => -400.0,
            })
            .collect();
        let mut result = DiagnosticResult::new(ENERGY, "Energy", terminal)
            .text("stop", stop)
            .number("steps", steps as f64, "")
            .number("peak", peak, "J/m");
        if let Some(&last) = levels.last() {
            result = result.number("final_level", last, "dB");
        }
        result
            .array("time", Array::real("s", self.times), &[])
            .array("energy", Array::real("J/m", self.energies), &["time"])
            .array("level", Array::real("dB", levels), &["time"])
    }
}
