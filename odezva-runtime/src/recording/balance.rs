//! Energy balances: where each run's power goes.
//!
//! Ports and open faces take the power of their outgoing waves, ½|b|².
//! Materials absorb `½ Re(F (C + jωP)*)` per unit volume at each lossy
//! scalar, F being the field, C its conduction current and P its
//! polarization; a node on an interface splits its loss between the lossy
//! materials beside it as the solver says.

use super::{
    ExitKind, Fields, Incident, Loss, Lossy, Plan, Times,
    spectral::DftBank,
    waves::{FrequencyWaves, TimeWaves},
};
use crate::{
    data::material::MaterialId,
    jobs::results::{
        Array, ArrayData, BalanceMaterial, Complex, EnergyBalance, EnergyTotals, OutputData,
    },
};
use std::f64::consts::PI;

/// Where a lossy scalar's series are in its bank.
#[derive(Debug, Clone, Copy)]
struct Series {
    magnetic: bool,
    field: usize,
    current: Option<usize>,
    polarization: Option<usize>,
}

/// The materials of the lossy scalars, each scalar's shares as indices.
struct Owners {
    materials: Vec<BalanceMaterial>,
    shares: Vec<Vec<(usize, f64)>>,
}

impl Owners {
    fn new(plan: &Plan) -> Self {
        let mut ids: Vec<MaterialId> = Vec::new();
        for lossy in &plan.lossy {
            for &(id, _) in &lossy.shares {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        // In the model's order.
        let model = &plan.input.model.materials;
        let position = |id: &MaterialId| model.iter().position(|m| m.id == *id);
        ids.sort_by_key(position);
        let materials = ids
            .iter()
            .map(|&id| BalanceMaterial {
                id,
                name: model
                    .iter()
                    .find(|material| material.id == id)
                    .map_or_else(|| id.to_string(), |material| material.name.clone()),
            })
            .collect();
        let shares = plan
            .lossy
            .iter()
            .map(|lossy| {
                lossy
                    .shares
                    .iter()
                    .map(|(id, share)| (ids.iter().position(|known| known == id).unwrap(), *share))
                    .collect()
            })
            .collect();
        Self { materials, shares }
    }
}

/// `½ Re(F (C + jωP)*)`.
fn loss_density(loss: Loss<Complex>, angular: f64) -> f64 {
    let current = loss.current + Complex::new(0.0, angular) * loss.polarization;
    0.5 * (loss.field * current.conj()).re
}

pub(super) struct TimeBalance {
    series: Vec<Series>,
    counts: [usize; 2],
    /// Electric and magnetic, started at the first step.
    banks: Option<[DftBank; 2]>,
    frequencies: Vec<f64>,
    dt: f64,
    losses: Vec<Loss<f64>>,
    values: [Vec<f64>; 2],
    previous: Vec<Loss<f64>>,
    absorbed: f64,
}

impl TimeBalance {
    pub fn new(lossy: &[Lossy], frequencies: &[f64], dt: f64) -> Self {
        let mut counts = [0, 0];
        let series = lossy
            .iter()
            .map(|lossy| {
                let count = &mut counts[usize::from(lossy.magnetic)];
                let mut next = || {
                    *count += 1;
                    *count - 1
                };
                Series {
                    magnetic: lossy.magnetic,
                    field: next(),
                    current: lossy.conduction.then(&mut next),
                    polarization: lossy.dispersive.then(&mut next),
                }
            })
            .collect();
        Self {
            series,
            counts,
            banks: None,
            frequencies: frequencies.to_vec(),
            dt,
            losses: vec![Loss::default(); lossy.len()],
            values: [vec![0.0; counts[0]], vec![0.0; counts[1]]],
            previous: vec![Loss::default(); lossy.len()],
            absorbed: 0.0,
        }
    }

    pub fn record(&mut self, plan: &Plan, fields: &impl Fields<f64>, times: Times) {
        if self.series.is_empty() {
            return;
        }
        let (frequencies, dt, counts) = (&self.frequencies, self.dt, self.counts);
        let banks = self.banks.get_or_insert_with(|| {
            [
                DftBank::new(frequencies, counts[0], times.e, dt),
                DftBank::new(frequencies, counts[1], times.h, dt),
            ]
        });
        fields.losses(&mut self.losses);
        for (((series, loss), previous), lossy) in self
            .series
            .iter()
            .zip(&self.losses)
            .zip(&mut self.previous)
            .zip(&plan.lossy)
        {
            let values = &mut self.values[usize::from(series.magnetic)];
            values[series.field] = loss.field;
            if let Some(index) = series.current {
                values[index] = loss.current;
            }
            if let Some(index) = series.polarization {
                values[index] = loss.polarization;
            }
            // F C, and F dP/dt by the trapezoid rule.
            let work = loss.field * loss.current * dt
                + 0.5 * (loss.field + previous.field) * (loss.polarization - previous.polarization);
            self.absorbed += lossy.volume * work;
            *previous = *loss;
        }
        for (bank, values) in banks.iter_mut().zip(&self.values) {
            if !values.is_empty() {
                bank.add(values);
            }
        }
    }

    pub fn finish(
        self,
        plan: &Plan,
        waves: &TimeWaves,
        (power, energy): (&'static str, &'static str),
        stored: f64,
        modulation: f64,
    ) -> OutputData<Array> {
        let owners = Owners::new(plan);
        let signal = waves.signal();
        let mut absorbed = vec![vec![0.0; self.frequencies.len()]; owners.materials.len()];
        if let Some(banks) = &self.banks {
            for (k, &frequency) in self.frequencies.iter().enumerate() {
                let spectrum = signal.sums()[k];
                let angular = 2.0 * PI * frequency;
                for ((series, lossy), shares) in
                    self.series.iter().zip(&plan.lossy).zip(&owners.shares)
                {
                    let bank = &banks[usize::from(series.magnetic)];
                    let at = |index: Option<usize>| {
                        index.map_or(Complex::ZERO, |index| bank.sum(k, index) / spectrum)
                    };
                    let loss = Loss {
                        field: at(Some(series.field)),
                        current: at(series.current),
                        polarization: at(series.polarization),
                    };
                    let density = lossy.volume * loss_density(loss, angular);
                    for &(material, share) in shares {
                        absorbed[material][k] += share * density;
                    }
                }
            }
        }
        let (injected, energies) = waves.energies();
        let mut totals = EnergyTotals {
            unit: energy.into(),
            injected,
            ports: 0.0,
            radiated: 0.0,
            absorbed: self.absorbed,
            stored,
            modulation,
            residual: 0.0,
        };
        for (exit, energy) in plan.exits.iter().zip(energies) {
            match exit.kind {
                ExitKind::Port { .. } => totals.ports += energy,
                ExitKind::Face(_) => totals.radiated += energy,
            }
        }
        totals.residual = injected + modulation
            - totals.ports
            - totals.radiated
            - totals.absorbed
            - totals.stored;
        balance(
            plan,
            waves.incident(),
            &waves.spectra(),
            owners.materials,
            absorbed,
            power,
            Some(totals),
        )
    }
}

pub(super) struct FrequencyBalance {
    losses: Vec<Loss<Complex>>,
    /// Per lossy scalar, over the frequencies.
    densities: Vec<Vec<f64>>,
}

impl FrequencyBalance {
    pub fn new(lossy: usize, frequencies: usize) -> Self {
        Self {
            losses: vec![Loss::default(); lossy],
            densities: vec![vec![0.0; frequencies]; lossy],
        }
    }

    pub fn record(&mut self, fields: &impl Fields<Complex>, index: usize, frequency: f64) {
        if self.losses.is_empty() {
            return;
        }
        fields.losses(&mut self.losses);
        let angular = 2.0 * PI * frequency;
        for (densities, loss) in self.densities.iter_mut().zip(&self.losses) {
            densities[index] = loss_density(*loss, angular);
        }
    }

    pub fn finish(self, plan: &Plan, waves: &FrequencyWaves, power: &str) -> OutputData<Array> {
        let owners = Owners::new(plan);
        let mut absorbed = vec![vec![0.0; plan.frequencies.len()]; owners.materials.len()];
        for ((densities, lossy), shares) in
            self.densities.iter().zip(&plan.lossy).zip(&owners.shares)
        {
            for &(material, share) in shares {
                for (total, density) in absorbed[material].iter_mut().zip(densities) {
                    *total += share * lossy.volume * density;
                }
            }
        }
        balance(
            plan,
            waves.incident(),
            waves.spectra(),
            owners.materials,
            absorbed,
            power,
            None,
        )
    }
}

/// The balance from each exit's outgoing wave spectrum and each material's
/// absorption.
fn balance(
    plan: &Plan,
    incident: Incident,
    spectra: &[Vec<Complex>],
    materials: Vec<BalanceMaterial>,
    absorbed: Vec<Vec<f64>>,
    power: &str,
    totals: Option<EnergyTotals>,
) -> OutputData<Array> {
    let count = plan.frequencies.len();
    let incoming = 0.5 * incident.amplitude * incident.amplitude / incident.eta;
    let mut residual = vec![incoming; count];
    let mut port_terminals = Vec::new();
    let mut face_names = Vec::new();
    let (mut ports, mut faces) = (Vec::new(), Vec::new());
    for (exit, spectrum) in plan.exits.iter().zip(spectra) {
        let powers: Vec<f64> = spectrum.iter().map(|b| 0.5 * b.abs().powi(2)).collect();
        for (residual, power) in residual.iter_mut().zip(&powers) {
            *residual -= power;
        }
        match exit.kind {
            ExitKind::Port { terminal, .. } => {
                port_terminals.push(terminal);
                ports.extend(powers);
            }
            ExitKind::Face(face) => {
                face_names.push(face);
                faces.extend(powers);
            }
        }
    }
    for material in &absorbed {
        for (residual, power) in residual.iter_mut().zip(material) {
            *residual -= power;
        }
    }
    let table = |rows: usize, values: Vec<f64>| {
        Array::new(vec![rows, count], power, ArrayData::Real(values))
    };
    OutputData::EnergyBalance(EnergyBalance {
        frequencies: Array::real("Hz", plan.frequencies.clone()),
        incident: Array::real(power, vec![incoming; count]),
        ports: table(port_terminals.len(), ports),
        port_terminals,
        faces: table(face_names.len(), faces),
        face_names,
        materials: table(materials.len(), absorbed.concat()),
        material_ids: materials,
        residual: Array::real(power, residual),
        totals,
    })
}
