//! What the 2D FDTD can tell about its own runs: the mesh, the materials
//! each component sees and how the energy decayed.

use super::{
    fields::Fields,
    general::General,
    medium::{C_0, EPS_0, MU_0, Materials},
    space::{Component, Space, position, span},
};
use crate::{
    data::{capability::DiagnosticSpec, excitation::Terminal},
    jobs::{
        results::{Array, ArrayData, DiagnosticResult},
        solver::SolverInput,
    },
};

pub(super) const MESH: &str = "mesh";
pub(super) const MATERIALS: &str = "materials";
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
            MATERIALS,
            "Materials",
            false,
            "three values per point of each component",
            "Per field component on its own lattice: the relative permittivity (permeability \
             for H) and conductivity it sees at t = 0, averaged over its cell where materials \
             meet, whether it is held at 0 inside a conductor, and whether it takes the general \
             update of varying, dispersive or nonlinear materials.",
        ),
        DiagnosticSpec::new(
            super::port::PORTS,
            "Ports",
            false,
            "small",
            "Per port mode: its line, its fields along it at the mode frequency, its cutoff, \
             wave impedance, and β and effective index over the frequencies.",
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
    let mut per_wavelength = vec![0.0; cx * cz];
    let mut fewest = f64::INFINITY;
    for i in 0..cx {
        for k in 0..cz {
            let medium = &materials.media[materials.at(x.clamp(cell_x[i]), z.clamp(cell_z[k]))];
            // No wave runs inside a perfect conductor: it gets vacuum's
            // value, which JSON can carry, and counts for no minimum.
            let wave = !medium.pec && medium.max_index > 0.0;
            let index = if wave { medium.max_index } else { 1.0 };
            let value = C_0 / (max_frequency * index) / x.h[i].max(z.h[k]);
            per_wavelength[i * cz + k] = value;
            let inside = (x.first..x.last).contains(&i) && (z.first..z.last).contains(&k);
            if wave && inside {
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

/// Per component, on its lattice with the PML: ε_r or μ_r, σ or σ_m,
/// held at 0, general.
pub(super) fn materials(
    input: &SolverInput,
    space: &Space,
    materials: &Materials,
) -> Result<DiagnosticResult<Array>, String> {
    let fields = Fields::new(space, true, true);
    let general = General::new(input, space, materials, &fields)?;
    let (nx, nz) = (space.x.len(), space.z.len());
    let mut result = DiagnosticResult::new(MATERIALS, "Materials", None);
    for component in Component::ALL {
        let name = format!("{component:?}").to_lowercase();
        let (lx, lz) = component.lattice();
        let xs: Vec<f64> = span(lx, nx).map(|p| position(&space.x, lx, p)).collect();
        let zs: Vec<f64> = span(lz, nz).map(|q| position(&space.z, lz, q)).collect();
        let seen = space.seen(component);
        let (vacuum, relative, conductivity, unit) = match component.electric() {
            true => (EPS_0, "eps_r", "sigma", "S/m"),
            false => (MU_0, "mu_r", "sigma_m", "Ω/m"),
        };
        let count = xs.len() * zs.len();
        let (mut values, mut sigmas) = (Vec::with_capacity(count), Vec::with_capacity(count));
        let (mut held, mut generals) = (Vec::with_capacity(count), Vec::with_capacity(count));
        // x outer, z inner, as the other 2D arrays.
        for p in span(lx, nx) {
            for q in span(lz, nz) {
                let i = space.layout.at(p, q);
                let point = general.at(component, i);
                values.push(point.map_or(seen.value[i] / vacuum, |point| point.relative));
                sigmas.push(point.map_or(seen.sigma[i], |point| point.conductivity()));
                held.push(f64::from(seen.fixed[i]));
                generals.push(f64::from(point.is_some()));
            }
        }
        let (x, z) = (format!("x_{name}"), format!("z_{name}"));
        let shape = vec![xs.len(), zs.len()];
        let axes = [x.as_str(), z.as_str()];
        let grid =
            |unit: &str, values: Vec<f64>| Array::new(shape.clone(), unit, ArrayData::Real(values));
        result = result
            .array(&x, Array::real("m", xs), &[])
            .array(&z, Array::real("m", zs), &[])
            .array(&format!("{relative}_{name}"), grid("", values), &axes)
            .array(&format!("{conductivity}_{name}"), grid(unit, sigmas), &axes)
            .array(&format!("held_{name}"), grid("", held), &axes)
            .array(&format!("general_{name}"), grid("", generals), &axes);
    }
    Ok(result)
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
