//! What the solver can tell about its own runs: the mesh, the materials it
//! sees, how the energy decayed, and the signals it computes on the way.

use super::{
    general::General,
    grid::{COURANT, Grid},
    medium::{EPS_0, MU_0},
    spectral::Dft,
};
use crate::{
    data::{capability::DiagnosticSpec, excitation::Terminal},
    jobs::results::{Array, ArrayData, DiagnosticResult},
};

pub(super) const MESH: &str = "mesh";
pub(super) const MATERIALS: &str = "materials";
pub(super) const MATERIALS_OVER_TIME: &str = "materials_over_time";
pub(super) const ENERGY: &str = "energy";
pub(super) const PORT_SIGNALS: &str = "port_signals";
pub(super) const EXCITATION: &str = "excitation";

pub(super) fn specs() -> Vec<DiagnosticSpec> {
    vec![
        DiagnosticSpec::new(
            MESH,
            "Mesh",
            false,
            "small",
            "The nodes and cells, cell sizes, cells per wavelength at the highest frequency, and \
             the time step.",
        ),
        DiagnosticSpec::new(
            MATERIALS,
            "Materials",
            false,
            "small",
            "Relative permittivity and conductivity at the nodes, relative permeability and \
             magnetic conductivity at the cells, at t = 0; the PML's conductivities included.",
        ),
        DiagnosticSpec::new(
            MATERIALS_OVER_TIME,
            "Materials over time",
            false,
            "four values per node or cell per sample",
            "The same properties sampled every material sampling step during the first run; only \
             for time-varying materials.",
        ),
        DiagnosticSpec::new(
            ENERGY,
            "Energy",
            true,
            "small",
            "The electromagnetic energy in the domain over time, its level below the peak, and \
             why the run stopped.",
        ),
        DiagnosticSpec::new(
            PORT_SIGNALS,
            "Port signals",
            true,
            "one value per step per port mode",
            "The incident wave and each port mode's outgoing wave at every step, before any \
             Fourier transform.",
        ),
        DiagnosticSpec::new(
            EXCITATION,
            "Excitation",
            true,
            "one value per step",
            "The incident field as injected at every step, and its spectrum.",
        ),
    ]
}

pub(super) fn mesh(grid: &Grid, max_frequency: f64) -> DiagnosticResult<Array> {
    let cells = grid.h.len();
    let cell_z: Vec<f64> = (0..cells).map(|j| grid.center(j)).collect();
    let per_wavelength: Vec<f64> = (0..cells)
        .map(|j| grid.cells[j].mesh_speed() / max_frequency / grid.h[j])
        .collect();
    let fewest = (grid.first..grid.last)
        .filter(|&j| !grid.cells[j].pec)
        .map(|j| per_wavelength[j])
        .fold(f64::INFINITY, f64::min);
    DiagnosticResult::new(MESH, "Mesh", None)
        .number("dt", grid.dt, "s")
        .number("courant", COURANT, "")
        .number("nodes", grid.nodes() as f64, "")
        .number("cells", cells as f64, "")
        .number("extent_start", grid.x[grid.first], "m")
        .number("extent_end", grid.x[grid.last], "m")
        .number("fewest_cells_per_wavelength", fewest, "")
        .number("max_frequency", max_frequency, "Hz")
        .array("z", Array::real("m", grid.x.clone()), &[])
        .array("cell_z", Array::real("m", cell_z), &[])
        .array("cell_size", Array::real("m", grid.h.clone()), &["cell_z"])
        .array(
            "cells_per_wavelength",
            Array::real("", per_wavelength),
            &["cell_z"],
        )
}

/// The properties the update uses now, at every node and cell.
pub(super) struct MaterialValues {
    eps_r: Vec<f64>,
    sigma: Vec<f64>,
    pec: Vec<f64>,
    mu_r: Vec<f64>,
    sigma_m: Vec<f64>,
}

impl MaterialValues {
    /// Constant points from the update coefficients, which include the PML;
    /// varying and dispersive ones from `general`.
    pub fn new(grid: &Grid, general: &General) -> Self {
        let loss = |a: f64| (1.0 - a) / (1.0 + a);
        let mut values = Self {
            eps_r: grid.node_eps.iter().map(|eps| eps / EPS_0).collect(),
            sigma: (0..grid.nodes())
                .map(|i| match grid.node_pec[i] {
                    true => 0.0,
                    false => 2.0 * loss(grid.ca[i]) * grid.node_eps[i] / grid.dt,
                })
                .collect(),
            pec: grid.node_pec.iter().map(|&pec| f64::from(pec)).collect(),
            mu_r: grid.cells.iter().map(|medium| medium.mu / MU_0).collect(),
            sigma_m: (0..grid.h.len())
                .map(|j| 2.0 * loss(grid.da[j]) * grid.cells[j].mu / grid.dt)
                .collect(),
        };
        for (i, relative, conductivity) in general.node_values() {
            values.eps_r[i] = relative;
            values.sigma[i] = conductivity;
        }
        for (j, relative, conductivity) in general.cell_values() {
            values.mu_r[j] = relative;
            values.sigma_m[j] = conductivity;
        }
        values
    }

    pub fn diagnostic(self, grid: &Grid) -> DiagnosticResult<Array> {
        let cell_z = (0..grid.h.len()).map(|j| grid.center(j)).collect();
        DiagnosticResult::new(MATERIALS, "Materials", None)
            .array("z", Array::real("m", grid.x.clone()), &[])
            .array("cell_z", Array::real("m", cell_z), &[])
            .array("eps_r", Array::real("", self.eps_r), &["z"])
            .array("sigma", Array::real("S/m", self.sigma), &["z"])
            .array("pec", Array::real("", self.pec), &["z"])
            .array("mu_r", Array::real("", self.mu_r), &["cell_z"])
            .array("sigma_m", Array::real("Ω/m", self.sigma_m), &["cell_z"])
    }
}

/// Material properties sampled during a run.
pub(super) struct MaterialSeries {
    step: f64,
    next: f64,
    times: Vec<f64>,
    samples: Vec<MaterialValues>,
}

impl MaterialSeries {
    pub fn new(step: f64) -> Self {
        Self {
            step,
            next: 0.0,
            times: Vec::new(),
            samples: Vec::new(),
        }
    }

    /// Samples at `time` if a sample is due.
    pub fn record(&mut self, grid: &Grid, general: &General, time: f64) {
        if time + grid.dt / 2.0 >= self.next {
            self.times.push(time);
            self.samples.push(MaterialValues::new(grid, general));
            self.next += self.step;
        }
    }

    pub fn finish(self, grid: &Grid) -> DiagnosticResult<Array> {
        let count = self.times.len();
        let stack = |pick: fn(&MaterialValues) -> &Vec<f64>, width: usize, unit: &str| {
            let data = self.samples.iter().flat_map(pick).copied().collect();
            Array::new(vec![count, width], unit, ArrayData::Real(data))
        };
        let (nodes, cells) = (grid.nodes(), grid.h.len());
        let cell_z = (0..cells).map(|j| grid.center(j)).collect();
        DiagnosticResult::new(MATERIALS_OVER_TIME, "Materials over time", None)
            .number("step", self.step, "s")
            .array("time", Array::real("s", self.times.clone()), &[])
            .array("z", Array::real("m", grid.x.clone()), &[])
            .array("cell_z", Array::real("m", cell_z), &[])
            .array("eps_r", stack(|v| &v.eps_r, nodes, ""), &["time", "z"])
            .array("sigma", stack(|v| &v.sigma, nodes, "S/m"), &["time", "z"])
            .array("mu_r", stack(|v| &v.mu_r, cells, ""), &["time", "cell_z"])
            .array(
                "sigma_m",
                stack(|v| &v.sigma_m, cells, "Ω/m"),
                &["time", "cell_z"],
            )
    }
}

/// The energy in the domain, sampled every few steps.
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

    pub fn finish(self, terminal: Terminal, stop: &str, steps: usize) -> DiagnosticResult<Array> {
        let peak = self.energies.iter().copied().fold(0.0, f64::max);
        let levels: Vec<f64> = self
            .energies
            .iter()
            .map(|&energy| match peak > 0.0 && energy > 0.0 {
                true => 10.0 * (energy / peak).log10(),
                false => -400.0,
            })
            .collect();
        let mut result = DiagnosticResult::new(ENERGY, "Energy", Some(terminal))
            .text("stop", stop)
            .number("steps", steps as f64, "")
            .number("peak", peak, "J/m²");
        if let Some(&last) = levels.last() {
            result = result.number("final_level", last, "dB");
        }
        result
            .array("time", Array::real("s", self.times), &[])
            .array("energy", Array::real("J/m²", self.energies), &["time"])
            .array("level", Array::real("dB", levels), &["time"])
    }
}

/// The incident and outgoing waves at the ports, one value per step.
pub(super) struct PortSignals {
    /// At the excited port, if the run excites one.
    incident: Option<Vec<f64>>,
    outgoing: Vec<(Terminal, Vec<f64>)>,
}

impl PortSignals {
    pub fn new(ports: impl Iterator<Item = Terminal>, excited: bool) -> Self {
        Self {
            incident: excited.then(Vec::new),
            outgoing: ports.map(|terminal| (terminal, Vec::new())).collect(),
        }
    }

    /// `outgoing` per port, in the order they were given.
    pub fn record(&mut self, incident: f64, outgoing: impl Iterator<Item = f64>) {
        if let Some(values) = &mut self.incident {
            values.push(incident);
        }
        for ((_, values), value) in self.outgoing.iter_mut().zip(outgoing) {
            values.push(value);
        }
    }

    pub fn finish(self, terminal: Terminal, dt: f64) -> DiagnosticResult<Array> {
        let samples = self.outgoing.first().map_or(0, |(_, values)| values.len());
        let mut result = DiagnosticResult::new(PORT_SIGNALS, "Port signals", Some(terminal)).array(
            "time",
            Array::real("s", times(samples, dt)),
            &[],
        );
        if let Some(values) = self.incident {
            result = result.array("incident", Array::real("V/m", values), &["time"]);
        }
        for (port, values) in self.outgoing {
            result = result.array(
                &format!("outgoing.{port}"),
                Array::real("V/m", values),
                &["time"],
            );
        }
        result
    }
}

/// The incident field as injected, one value per step.
pub(super) struct Injected {
    amplitude: f64,
    values: Vec<f64>,
}

impl Injected {
    pub fn new(amplitude: f64) -> Self {
        Self {
            amplitude,
            values: Vec::new(),
        }
    }

    pub fn record(&mut self, signal: f64) {
        self.values.push(self.amplitude * signal);
    }

    pub fn finish(
        self,
        terminal: Terminal,
        dt: f64,
        spectrum: &Dft,
        frequencies: &[f64],
    ) -> DiagnosticResult<Array> {
        let scale = self.amplitude * dt;
        let spectrum = spectrum.sums().iter().map(|&sum| sum * scale).collect();
        DiagnosticResult::new(EXCITATION, "Excitation", Some(terminal))
            .number("amplitude", self.amplitude, "V/m")
            .array("time", Array::real("s", times(self.values.len(), dt)), &[])
            .array("incident", Array::real("V/m", self.values), &["time"])
            .array("frequency", Array::real("Hz", frequencies.to_vec()), &[])
            .array(
                "spectrum",
                Array::complex("V·s/m", spectrum),
                &["frequency"],
            )
    }
}

fn times(count: usize, dt: f64) -> Vec<f64> {
    (0..count).map(|n| n as f64 * dt).collect()
}
