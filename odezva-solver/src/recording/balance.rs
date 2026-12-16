//! Energy balances: where each run's power goes.
//!
//! Ports and open faces take the power of their outgoing waves, ½|b|².
//! Materials absorb `½ Re(F (C + jωP)*)` per unit volume at each lossy
//! scalar, F being the field, C its conduction current and P its
//! polarization; a node on an interface splits its loss between the lossy
//! materials beside it as the solver says. Lumped elements absorb the same
//! with their voltage as F and their current as C.

use super::{
    ExitKind, Fields, Loss, Lossy, Plan, Times,
    spectral::DftBank,
    waves::{FrequencyWaves, TimeWaves},
};
use crate::{
    data::material::MaterialId,
    jobs::results::{
        Array, ArrayData, BalanceElement, BalanceMaterial, Complex, EnergyBalance, EnergyTotals,
        OutputData,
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

/// The materials and elements of the lossy scalars: each scalar's material
/// shares as indices, or its element's row.
struct Owners {
    materials: Vec<BalanceMaterial>,
    shares: Vec<Vec<(usize, f64)>>,
    elements: Vec<BalanceElement>,
    rows: Vec<Option<usize>>,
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
        let mut elements = Vec::new();
        let rows = plan
            .lossy
            .iter()
            .map(|lossy| {
                let id = lossy.element?;
                elements.push(BalanceElement {
                    id,
                    name: plan
                        .input
                        .model
                        .elements
                        .iter()
                        .find(|element| element.id == id)
                        .map_or_else(|| id.to_string(), |element| element.name.clone()),
                });
                Some(elements.len() - 1)
            })
            .collect();
        Self {
            materials,
            shares,
            elements,
            rows,
        }
    }

    /// Rows of zeros for the materials and the elements.
    fn tables(&self, count: usize) -> (Vec<Vec<f64>>, Vec<Vec<f64>>) {
        (
            vec![vec![0.0; count]; self.materials.len()],
            vec![vec![0.0; count]; self.elements.len()],
        )
    }

    /// Adds `density` (a scalar's power, its volume included) at frequency
    /// `k` to the scalar's materials or element.
    fn add(
        &self,
        scalar: usize,
        k: usize,
        density: f64,
        (materials, elements): &mut (Vec<Vec<f64>>, Vec<Vec<f64>>),
    ) {
        match self.rows[scalar] {
            Some(row) => elements[row][k] += density,
            None => {
                for &(material, share) in &self.shares[scalar] {
                    materials[material][k] += share * density;
                }
            }
        }
    }
}

/// What a solver knows of a whole run beyond the fields: the energy the
/// domain and its elements still hold, what time-varying materials and
/// elements gave, and what elements' resistances took, J/m² in 1D.
pub(super) struct Books {
    pub stored: f64,
    pub modulation: f64,
    pub dissipated: f64,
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
    /// Every how many steps its spectra take a sample.
    every: usize,
    losses: Vec<Loss<f64>>,
    values: [Vec<f64>; 2],
    previous: Vec<Loss<f64>>,
    absorbed: f64,
}

impl TimeBalance {
    /// Takes the spectra at frequency `k` from `other`, a run of the same
    /// plan driven by another tone. The totals stay this run's.
    pub fn adopt(&mut self, other: &TimeBalance, k: usize) {
        if let (Some(mine), Some(theirs)) = (&mut self.banks, &other.banks) {
            for (mine, theirs) in mine.iter_mut().zip(theirs) {
                mine.adopt(theirs, k);
            }
        }
    }

    /// Its spectra take every `every`-th step.
    pub fn new(lossy: &[Lossy], frequencies: &[f64], dt: f64, every: usize) -> Self {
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
            every,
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
        let (frequencies, dt, counts, every) =
            (&self.frequencies, self.dt, self.counts, self.every);
        let banks = self.banks.get_or_insert_with(|| {
            [
                DftBank::new(frequencies, counts[0], times.e, dt, every),
                DftBank::new(frequencies, counts[1], times.h, dt, every),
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
            // F C, and F dP/dt by the trapezoid rule. Booked losses are the
            // solver's.
            let work = loss.field * loss.current * dt
                + 0.5 * (loss.field + previous.field) * (loss.polarization - previous.polarization);
            if !lossy.booked {
                self.absorbed += lossy.volume * work;
            }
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
        books: Books,
    ) -> OutputData<Array> {
        let owners = Owners::new(plan);
        let signal = waves.signal();
        let mut absorbed = owners.tables(self.frequencies.len());
        if let Some(banks) = &self.banks {
            for (k, &frequency) in self.frequencies.iter().enumerate() {
                let spectrum = signal.sums()[k];
                let angular = 2.0 * PI * frequency;
                for (scalar, (series, lossy)) in self.series.iter().zip(&plan.lossy).enumerate() {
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
                    owners.add(scalar, k, density, &mut absorbed);
                }
            }
        }
        let (injected, energies) = waves.energies();
        let mut totals = EnergyTotals {
            unit: energy.into(),
            injected,
            ports: 0.0,
            radiated: 0.0,
            absorbed: self.absorbed + books.dissipated,
            stored: books.stored,
            modulation: books.modulation,
            residual: 0.0,
            radiation_efficiency: None,
            total_efficiency: None,
        };
        for (exit, energy) in plan.exits.iter().zip(energies) {
            match exit.kind {
                ExitKind::Port { .. } => totals.ports += energy,
                ExitKind::Face(_) => totals.radiated += energy,
            }
        }
        totals.residual = injected + totals.modulation
            - totals.ports
            - totals.radiated
            - totals.absorbed
            - totals.stored;
        let excited = waves.excited();
        if !excited.is_empty() {
            let back: f64 = excited.iter().map(|&exit| energies[exit]).sum();
            let accepted = injected - back + totals.modulation;
            totals.radiation_efficiency = Some(efficiency(totals.radiated, accepted, injected));
            totals.total_efficiency = Some(efficiency(totals.radiated, injected, injected));
        }
        balance(
            plan,
            (waves.incoming(plan), waves.excited()),
            &waves.spectra(plan),
            owners,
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
        let mut absorbed = owners.tables(plan.frequencies.len());
        for (scalar, (densities, lossy)) in self.densities.iter().zip(&plan.lossy).enumerate() {
            for (k, density) in densities.iter().enumerate() {
                owners.add(scalar, k, lossy.volume * density, &mut absorbed);
            }
        }
        balance(
            plan,
            (waves.incoming(), waves.excited()),
            waves.spectra(),
            owners,
            absorbed,
            power,
            None,
        )
    }
}

/// The balance from each exit's outgoing wave spectrum and each material's
/// and element's absorption, with the efficiencies of the excited port
/// mode's exit, if a port drives the run.
fn balance(
    plan: &Plan,
    (incoming, excited): (Vec<f64>, Vec<usize>),
    spectra: &[Vec<Complex>],
    owners: Owners,
    (absorbed, elements): (Vec<Vec<f64>>, Vec<Vec<f64>>),
    power: &str,
    totals: Option<EnergyTotals>,
) -> OutputData<Array> {
    let count = plan.frequencies.len();
    let mut residual = incoming.clone();
    let mut port_terminals = Vec::new();
    let mut face_names = Vec::new();
    let (mut ports, mut faces) = (Vec::new(), Vec::new());
    let mut radiated = vec![0.0; count];
    let mut reflected = vec![0.0; count];
    for (index, (exit, spectrum)) in plan.exits.iter().zip(spectra).enumerate() {
        let powers: Vec<f64> = spectrum.iter().map(|b| 0.5 * b.abs().powi(2)).collect();
        for (residual, power) in residual.iter_mut().zip(&powers) {
            *residual -= power;
        }
        if matches!(exit.kind, ExitKind::Face(_)) {
            for (sum, power) in radiated.iter_mut().zip(&powers) {
                *sum += power;
            }
        }
        if excited.contains(&index) {
            for (sum, power) in reflected.iter_mut().zip(&powers) {
                *sum += power;
            }
        }
        match exit.kind {
            ExitKind::Port { terminal, .. } => {
                port_terminals.push(terminal);
                ports.extend(powers);
            }
            // A face may be an exit per axis of the field; its row sums them.
            ExitKind::Face(face) => match face_names.iter().position(|known| *known == face) {
                Some(row) => {
                    for (sum, power) in faces[row * count..].iter_mut().zip(&powers) {
                        *sum += power;
                    }
                }
                None => {
                    face_names.push(face);
                    faces.extend(powers);
                }
            },
        }
    }
    for row in absorbed.iter().chain(&elements) {
        for (residual, power) in residual.iter_mut().zip(row) {
            *residual -= power;
        }
    }
    let table = |rows: usize, values: Vec<f64>| {
        Array::new(vec![rows, count], power, ArrayData::Real(values))
    };
    OutputData::EnergyBalance(EnergyBalance {
        frequencies: Array::real("Hz", plan.frequencies.clone()),
        incident: Array::real(power, incoming.clone()),
        ports: table(port_terminals.len(), ports),
        port_terminals,
        faces: table(face_names.len(), faces),
        face_names,
        materials: table(owners.materials.len(), absorbed.concat()),
        material_ids: owners.materials,
        elements: (!owners.elements.is_empty())
            .then(|| table(owners.elements.len(), elements.concat())),
        element_ids: owners.elements,
        residual: Array::real(power, residual),
        radiation_efficiency: (!excited.is_empty()).then(|| {
            let values = radiated
                .iter()
                .zip(&reflected)
                .zip(&incoming)
                .map(|((&out, &back), &incoming)| efficiency(out, incoming - back, incoming))
                .collect();
            Array::real("", values)
        }),
        total_efficiency: (!excited.is_empty()).then(|| {
            let values = radiated
                .iter()
                .zip(&incoming)
                .map(|(&out, &incoming)| efficiency(out, incoming, incoming))
                .collect();
            Array::real("", values)
        }),
        totals,
    })
}

/// `radiated / base`, or 0 when `base` is below 10⁻¹² of `incident`, where
/// the ratio would be noise.
fn efficiency(radiated: f64, base: f64, incident: f64) -> f64 {
    if base > 1e-12 * incident.abs() {
        radiated / base
    } else {
        0.0
    }
}
