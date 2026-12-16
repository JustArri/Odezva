//! Energy balances: where each run's power goes.
//!
//! Ports and open faces take the power of their outgoing waves, ½|b|².
//! Materials absorb `½ Re(F (C + jωP)*)` per unit volume at each lossy
//! scalar, F being the field, C its conduction current and P its
//! polarization; a node on an interface splits its loss between the lossy
//! materials beside it as the solver says. Lumped elements absorb the same
//! with their voltage as F and their current as C.

use super::{
    ExitKind, Fields, FluxOwner, Loss, Plan, Times,
    spectral::DftBank,
    waves::{FrequencyWaves, TimeWaves},
};
use crate::{
    data::{excitation::ExcitationId, material::MaterialId},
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

/// The flux lines' spectra and running totals in a time-domain run.
struct Fluxes {
    /// Per term: the grid's E then the incident E, at E's times; the
    /// grid's H then the incident H, at H's times.
    banks: Option<[DftBank; 2]>,
    e: Vec<f64>,
    h: Vec<f64>,
    incident_e: Vec<f64>,
    incident_h: Vec<f64>,
    previous_e: Vec<f64>,
    previous_incident_e: Vec<f64>,
    values: [Vec<f64>; 2],
    /// Per line, over the run: the total field's flux and the incident
    /// one's, J/m in 2D.
    total: Vec<f64>,
    incident: Vec<f64>,
    started: bool,
}

impl Fluxes {
    fn new(terms: usize, lines: usize) -> Self {
        Self {
            banks: None,
            e: vec![0.0; terms],
            h: vec![0.0; terms],
            incident_e: vec![0.0; terms],
            incident_h: vec![0.0; terms],
            previous_e: vec![0.0; terms],
            previous_incident_e: vec![0.0; terms],
            values: [vec![0.0; 2 * terms], vec![0.0; 2 * terms]],
            total: vec![0.0; lines],
            incident: vec![0.0; lines],
            started: false,
        }
    }

    fn record(&mut self, plan: &Plan, fields: &impl Fields<f64>, times: Times, setup: BankSetup) {
        let terms = self.e.len();
        if terms == 0 {
            return;
        }
        fields.fluxes(
            &mut self.e,
            &mut self.h,
            &mut self.incident_e,
            &mut self.incident_h,
        );
        let banks = self.banks.get_or_insert_with(|| {
            [
                DftBank::new(setup.frequencies, 2 * terms, times.e, setup.dt, setup.every),
                DftBank::new(setup.frequencies, 2 * terms, times.h, setup.dt, setup.every),
            ]
        });
        self.values[0][..terms].copy_from_slice(&self.e);
        self.values[0][terms..].copy_from_slice(&self.incident_e);
        self.values[1][..terms].copy_from_slice(&self.h);
        self.values[1][terms..].copy_from_slice(&self.incident_h);
        banks[0].add(&self.values[0]);
        banks[1].add(&self.values[1]);
        // H is half a step before E: it pairs with the mean of E then and a
        // step earlier.
        if self.started {
            let mut term = 0;
            for (line, flux) in plan.fluxes.iter().enumerate() {
                let (mut total, mut incident) = (0.0, 0.0);
                for &weight in &flux.weights {
                    let e_incident = 0.5 * (self.incident_e[term] + self.previous_incident_e[term]);
                    let e = 0.5 * (self.e[term] + self.previous_e[term]) + e_incident;
                    let h_incident = self.incident_h[term];
                    total += weight * e * (self.h[term] + h_incident);
                    incident += weight * e_incident * h_incident;
                    term += 1;
                }
                self.total[line] += total * setup.dt;
                self.incident[line] += incident * setup.dt;
            }
        }
        self.previous_e.copy_from_slice(&self.e);
        self.previous_incident_e.copy_from_slice(&self.incident_e);
        self.started = true;
    }

    /// Per line at each picked frequency, divided by the reference
    /// spectrum: the scattered, incident and total powers, ½ Re(E H*).
    fn powers(&self, plan: &Plan, spectra: &[Complex]) -> Vec<[Vec<f64>; 3]> {
        let terms = self.e.len();
        let mut lines = vec![[Vec::new(), Vec::new(), Vec::new()]; plan.fluxes.len()];
        let Some([electric, magnetic]) = &self.banks else {
            for line in &mut lines {
                *line = [0, 1, 2].map(|_| vec![0.0; spectra.len()]);
            }
            return lines;
        };
        for (k, &spectrum) in spectra.iter().enumerate() {
            let scale = 1.0 / spectrum.abs().powi(2);
            let mut term = 0;
            for (line, flux) in lines.iter_mut().zip(&plan.fluxes) {
                let (mut scattered, mut incident, mut total) = (0.0, 0.0, 0.0);
                for &weight in &flux.weights {
                    let (e, h) = (electric.sum(k, term), magnetic.sum(k, term));
                    let (ei, hi) = (electric.sum(k, terms + term), magnetic.sum(k, terms + term));
                    scattered += weight * (e * h.conj()).re;
                    incident += weight * (ei * hi.conj()).re;
                    total += weight * ((e + ei) * (h + hi).conj()).re;
                    term += 1;
                }
                line[0].push(0.5 * scattered * scale);
                line[1].push(0.5 * incident * scale);
                line[2].push(0.5 * total * scale);
            }
        }
        lines
    }
}

/// How a run's banks transform.
#[derive(Clone, Copy)]
struct BankSetup<'a> {
    frequencies: &'a [f64],
    dt: f64,
    every: usize,
}

pub(super) struct TimeBalance {
    series: Vec<Series>,
    counts: [usize; 2],
    /// Electric and magnetic, started at the first step.
    banks: Option<[DftBank; 2]>,
    /// The plan's frequencies the balance is taken at, and their indices.
    frequencies: Vec<f64>,
    picks: Vec<usize>,
    dt: f64,
    /// Every how many steps its spectra take a sample.
    every: usize,
    losses: Vec<Loss<f64>>,
    values: [Vec<f64>; 2],
    previous: Vec<Loss<f64>>,
    absorbed: f64,
    fluxes: Fluxes,
}

impl TimeBalance {
    /// Takes the spectra at frequency `k` of the plan from `other`, a run
    /// of the same plan driven by another tone, if the balance is taken
    /// there. The totals stay this run's.
    /// As [`super::TimeRun::join_imaginary`]: spectra join, and what
    /// was absorbed and what crossed each line over the run add, since a
    /// complex field's power is its real part's plus its imaginary part's.
    pub fn join_imaginary(&mut self, other: &TimeBalance) {
        let pairs = [
            (&mut self.banks, &other.banks),
            (&mut self.fluxes.banks, &other.fluxes.banks),
        ];
        for (mine, theirs) in pairs {
            if let (Some(mine), Some(theirs)) = (mine, theirs) {
                for (mine, theirs) in mine.iter_mut().zip(theirs) {
                    mine.join_imaginary(theirs);
                }
            }
        }
        self.absorbed += other.absorbed;
        for (mine, theirs) in self.fluxes.total.iter_mut().zip(&other.fluxes.total) {
            *mine += theirs;
        }
        for (mine, theirs) in self.fluxes.incident.iter_mut().zip(&other.fluxes.incident) {
            *mine += theirs;
        }
    }

    pub fn adopt(&mut self, other: &TimeBalance, k: usize) {
        let Some(k) = self.picks.iter().position(|&pick| pick == k) else {
            return;
        };
        if let (Some(mine), Some(theirs)) = (&mut self.banks, &other.banks) {
            for (mine, theirs) in mine.iter_mut().zip(theirs) {
                mine.adopt(theirs, k);
            }
        }
        if let (Some(mine), Some(theirs)) = (&mut self.fluxes.banks, &other.fluxes.banks) {
            for (mine, theirs) in mine.iter_mut().zip(theirs) {
                mine.adopt(theirs, k);
            }
        }
    }

    /// Its spectra take every `every`-th step.
    pub fn new(plan: &Plan, dt: f64, every: usize) -> Self {
        let lossy = &plan.lossy;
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
        let picks = plan.balance_indices();
        Self {
            series,
            counts,
            banks: None,
            frequencies: picks.iter().map(|&k| plan.frequencies[k]).collect(),
            picks,
            dt,
            every,
            losses: vec![Loss::default(); lossy.len()],
            values: [vec![0.0; counts[0]], vec![0.0; counts[1]]],
            previous: vec![Loss::default(); lossy.len()],
            absorbed: 0.0,
            fluxes: Fluxes::new(plan.flux_terms(), plan.fluxes.len()),
        }
    }

    pub fn record(&mut self, plan: &Plan, fields: &impl Fields<f64>, times: Times) {
        let setup = BankSetup {
            frequencies: &self.frequencies,
            dt: self.dt,
            every: self.every,
        };
        self.fluxes.record(plan, fields, times, setup);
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
        let spectra: Vec<Complex> = self.picks.iter().map(|&k| signal.sums()[k]).collect();
        let mut absorbed = owners.tables(self.picks.len());
        if let Some(banks) = &self.banks {
            for (k, (&frequency, &spectrum)) in self.frequencies.iter().zip(&spectra).enumerate() {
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
        let lines = self.fluxes.powers(plan, &spectra);
        let (injected, energies) = waves.energies();
        // A wave entering through a total-field box brings in its flux
        // through the faces it enters by.
        let entering: f64 = self
            .fluxes
            .incident
            .iter()
            .map(|&flux| (-flux).max(0.0))
            .sum();
        let plane = entering > 0.0;
        let driven = driven(plan, &waves.excited());
        let launched = launched(plan, &driven, |line| {
            self.fluxes.total[line] + (-self.fluxes.incident[line]).max(0.0)
        });
        let mut totals = EnergyTotals {
            unit: energy.into(),
            injected: if plane {
                entering
            } else {
                launched.unwrap_or(injected)
            },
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
        for ((line, &total), &incident) in plan
            .fluxes
            .iter()
            .zip(&self.fluxes.total)
            .zip(&self.fluxes.incident)
        {
            let leaving = total + (-incident).max(0.0);
            match line.owner {
                FluxOwner::Face(_) => totals.radiated += leaving,
                // What its listed modes took is already in.
                FluxOwner::Port(id) => {
                    let listed: f64 = plan
                        .port_exits()
                        .filter(|(_, terminal, _)| terminal.excitation == id)
                        .map(|(index, _, _)| energies[index])
                        .sum();
                    totals.ports += leaving - listed;
                }
                FluxOwner::Launch(_) => {}
            }
        }
        totals.residual = totals.injected + totals.modulation
            - totals.ports
            - totals.radiated
            - totals.absorbed
            - totals.stored;
        let excited = waves.excited();
        if !excited.is_empty() {
            let back: f64 = excited.iter().map(|&exit| energies[exit]).sum();
            let accepted = totals.injected - back + totals.modulation;
            totals.radiation_efficiency =
                Some(efficiency(totals.radiated, accepted, totals.injected));
            totals.total_efficiency = Some(efficiency(
                totals.radiated,
                totals.injected,
                totals.injected,
            ));
        }
        let pick = |values: Vec<f64>| self.picks.iter().map(|&k| values[k]).collect::<Vec<_>>();
        let incoming = pick(waves.incoming(plan));
        let exit_spectra: Vec<Vec<Complex>> = waves
            .spectra(plan)
            .into_iter()
            .map(|spectrum| self.picks.iter().map(|&k| spectrum[k]).collect())
            .collect();
        balance(
            plan,
            Taken {
                frequencies: self.frequencies,
                incoming,
                excited: waves.excited(),
                spectra: exit_spectra,
                lines,
            },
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
        let picks = plan.balance_indices();
        let mut absorbed = owners.tables(picks.len());
        for (scalar, (densities, lossy)) in self.densities.iter().zip(&plan.lossy).enumerate() {
            for (k, &pick) in picks.iter().enumerate() {
                owners.add(scalar, k, lossy.volume * densities[pick], &mut absorbed);
            }
        }
        let incoming = waves.incoming();
        balance(
            plan,
            Taken {
                frequencies: picks.iter().map(|&k| plan.frequencies[k]).collect(),
                incoming: picks.iter().map(|&k| incoming[k]).collect(),
                excited: waves.excited(),
                spectra: waves
                    .spectra()
                    .iter()
                    .map(|spectrum| picks.iter().map(|&k| spectrum[k]).collect())
                    .collect(),
                lines: Vec::new(),
            },
            owners,
            absorbed,
            power,
            None,
        )
    }
}

/// What a run measured, at the frequencies the balance is taken at.
struct Taken {
    frequencies: Vec<f64>,
    /// The power each drive brings in, as the waves say.
    incoming: Vec<f64>,
    excited: Vec<usize>,
    /// Each exit's outgoing wave.
    spectra: Vec<Vec<Complex>>,
    /// Per flux line: its scattered, incident and total powers.
    lines: Vec<[Vec<f64>; 3]>,
}

/// The balance from each exit's outgoing wave spectrum, each flux line's
/// powers and each material's and element's absorption, with the
/// efficiencies of the excited port mode's exit, if a port drives the run.
fn balance(
    plan: &Plan,
    taken: Taken,
    owners: Owners,
    (absorbed, elements): (Vec<Vec<f64>>, Vec<Vec<f64>>),
    power: &str,
    totals: Option<EnergyTotals>,
) -> OutputData<Array> {
    let Taken {
        frequencies,
        incoming,
        excited,
        spectra,
        lines,
    } = taken;
    let count = frequencies.len();
    // A wave entering through a total-field box brings in its flux through
    // the faces it enters by; its intensity is what the waves call
    // incoming.
    let entering: Vec<f64> = (0..count)
        .map(|k| lines.iter().map(|line| (-line[1][k]).max(0.0)).sum())
        .collect();
    let plane = entering.iter().any(|&power| power > 0.0);
    let driven = driven(plan, &excited);
    let launched: Option<Vec<f64>> = (0..count)
        .map(|k| {
            launched(plan, &driven, |line| {
                lines[line][2][k] + (-lines[line][1][k]).max(0.0)
            })
        })
        .collect();
    let (incoming, intensity) = if plane {
        (entering, Some(incoming))
    } else {
        (launched.unwrap_or(incoming), None)
    };
    let mut residual = incoming.clone();
    let mut port_terminals = Vec::new();
    let mut face_names = Vec::new();
    let (mut ports, mut faces) = (Vec::new(), Vec::new());
    let mut radiated = vec![0.0; count];
    let mut reflected = vec![0.0; count];
    let mut listed: Vec<(ExcitationId, Vec<f64>)> = Vec::new();
    let mut add_face = |face, powers: &[f64], faces: &mut Vec<f64>| match face_names
        .iter()
        .position(|known| *known == face)
    {
        Some(row) => {
            for (sum, power) in faces[row * count..].iter_mut().zip(powers) {
                *sum += power;
            }
        }
        None => {
            face_names.push(face);
            faces.extend_from_slice(powers);
        }
    };
    for (index, (exit, spectrum)) in plan.exits.iter().zip(&spectra).enumerate() {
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
                match listed.iter_mut().find(|(id, _)| *id == terminal.excitation) {
                    Some((_, sum)) => {
                        for (sum, power) in sum.iter_mut().zip(&powers) {
                            *sum += power;
                        }
                    }
                    None => listed.push((terminal.excitation, powers.clone())),
                }
                ports.extend(powers);
            }
            // A face may be an exit per axis of the field; its row sums them.
            ExitKind::Face(face) => add_face(face, &powers, &mut faces),
        }
    }
    let mut other_mode_ports = Vec::new();
    let mut others = Vec::new();
    for (line, [_, incident, total]) in plan.fluxes.iter().zip(&lines) {
        // What leaves: the total field's flux, and the incident wave's
        // where it enters.
        let leaving: Vec<f64> = total
            .iter()
            .zip(incident)
            .map(|(&total, &incident)| total + (-incident).max(0.0))
            .collect();
        match line.owner {
            FluxOwner::Face(face) => {
                for (sum, power) in radiated.iter_mut().zip(&leaving) {
                    *sum += power;
                }
                for (residual, power) in residual.iter_mut().zip(&leaving) {
                    *residual -= power;
                }
                add_face(face, &leaving, &mut faces);
            }
            FluxOwner::Port(id) => {
                let modes = listed
                    .iter()
                    .find(|(known, _)| *known == id)
                    .map(|(_, powers)| powers.clone())
                    .unwrap_or_else(|| vec![0.0; count]);
                let other: Vec<f64> = leaving.iter().zip(&modes).map(|(l, m)| l - m).collect();
                for (residual, power) in residual.iter_mut().zip(&other) {
                    *residual -= power;
                }
                match other_mode_ports.iter().position(|known| *known == id) {
                    Some(row) => {
                        for (sum, power) in others[row * count..].iter_mut().zip(&other) {
                            *sum += power;
                        }
                    }
                    None => {
                        other_mode_ports.push(id);
                        others.extend(other);
                    }
                }
            }
            FluxOwner::Launch(_) => {}
        }
    }
    for row in absorbed.iter().chain(&elements) {
        for (residual, power) in residual.iter_mut().zip(row) {
            *residual -= power;
        }
    }
    let scattered = plane.then(|| {
        (0..count)
            .map(|k| lines.iter().map(|line| line[0][k]).sum())
            .collect::<Vec<f64>>()
    });
    let table = |rows: usize, values: Vec<f64>| {
        Array::new(vec![rows, count], power, ArrayData::Real(values))
    };
    OutputData::EnergyBalance(EnergyBalance {
        frequencies: Array::real("Hz", frequencies),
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
        other_modes: (!other_mode_ports.is_empty()).then(|| table(other_mode_ports.len(), others)),
        other_mode_ports,
        scattered: scattered.map(|values| Array::real(power, values)),
        intensity: intensity.map(|values| Array::real("W/m²", values)),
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

/// The ports whose modes drive the run.
fn driven(plan: &Plan, excited: &[usize]) -> Vec<ExcitationId> {
    let mut ids = Vec::new();
    for &exit in excited {
        if let ExitKind::Port { terminal, .. } = plan.exits[exit].kind
            && !ids.contains(&terminal.excitation)
        {
            ids.push(terminal.excitation);
        }
    }
    ids
}

/// What the driving ports' launches put in: per port, what leaves through
/// its stretch of the faces and what crosses the line inside its launch,
/// `leaving` of each flux line; `None` where a driving port has no launch
/// line.
fn launched(plan: &Plan, driven: &[ExcitationId], leaving: impl Fn(usize) -> f64) -> Option<f64> {
    let mut sum = 0.0;
    for &id in driven {
        let mut found = false;
        for (index, line) in plan.fluxes.iter().enumerate() {
            match line.owner {
                FluxOwner::Port(owner) if owner == id => sum += leaving(index),
                FluxOwner::Launch(owner) if owner == id => {
                    found = true;
                    sum += leaving(index);
                }
                _ => {}
            }
        }
        if !found {
            return None;
        }
    }
    (!driven.is_empty()).then_some(sum)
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
