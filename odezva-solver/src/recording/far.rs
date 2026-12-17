//! Far fields: a closed (Huygens) surface's tangential fields transformed
//! to the field far away. See `book/src/design/far-fields.md`.
//!
//! On the surface, of outward normal n̂, the equivalent currents are
//! J = n̂ × H and M = −n̂ × E. Their radiation vectors
//! N = ∑ J e^{jk r̂·r'} dS and L = ∑ M e^{jk r̂·r'} dS give, in 3D,
//! r E_θ = −jk/(4π) (L_φ + η N_θ) and r E_φ = jk/(4π) (L_θ − η N_φ), the
//! e^{−jkr} left out. In 2D, invariant along y, the line currents' Green's
//! function −j/4 H₀⁽²⁾(kρ) puts −√(k/(8π)) e^{jπ/4} in place of −jk/(4π)
//! and gives √ρ E. Walls the surface leans on are replaced by images.

use super::{Fields, Times};
use crate::{
    data::domain::Dimension,
    jobs::results::{Array, ArrayData, Complex, FarField, OutputData},
};
use std::f64::consts::PI;

const C0: f64 = 299_792_458.0;
const ETA0: f64 = 376.730_313_412;

/// The pattern step without one given: 5°.
pub const DEFAULT_STEP: f64 = 5.0 * PI / 180.0;

/// One sampled tangential component on the surface: where it is, and the
/// current one unit of it stands for, times its share of the surface (m²
/// in 3D, m in 2D): n̂ × ê dS for H, −n̂ × ê dS for E.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HuygensTerm {
    pub at: [f64; 3],
    pub current: [f64; 3],
}

/// A wall the surface leans on, at `at` across `axis`: electric (a perfect
/// conductor) or magnetic. `min` says it is the axis' lower face, so that
/// the field lies above it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mirror {
    pub axis: usize,
    pub at: f64,
    pub electric: bool,
    pub min: bool,
}

/// The surface a far field is transformed from, as a solver lays it out.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Huygens {
    /// The E components it samples, which give magnetic currents.
    pub electric: Vec<HuygensTerm>,
    /// The H components, which give electric currents.
    pub magnetic: Vec<HuygensTerm>,
    pub mirrors: Vec<Mirror>,
    /// The relative permittivity and permeability around it.
    pub medium: (f64, f64),
}

/// A far field being recorded over a time-domain run: the running DFT of
/// every term at one frequency.
#[derive(Debug, Clone)]
pub struct FarRecording {
    surface: usize,
    pub frequency: f64,
    step: f64,
    e: Vec<f64>,
    h: Vec<f64>,
    sums_e: Vec<Complex>,
    sums_h: Vec<Complex>,
    spectrum: Complex,
    every: usize,
    steps: usize,
}

impl FarRecording {
    pub fn new(surface: usize, huygens: &Huygens, frequency: f64, step: f64, every: usize) -> Self {
        let (electric, magnetic) = (huygens.electric.len(), huygens.magnetic.len());
        Self {
            surface,
            frequency,
            step,
            e: vec![0.0; electric],
            h: vec![0.0; magnetic],
            sums_e: vec![Complex::ZERO; electric],
            sums_h: vec![Complex::ZERO; magnetic],
            spectrum: Complex::ZERO,
            every,
            steps: 0,
        }
    }

    pub fn record(&mut self, fields: &impl Fields<f64>, times: Times, signal: f64) {
        let taken = self.steps.is_multiple_of(self.every);
        self.steps += 1;
        if !taken {
            return;
        }
        fields.huygens(self.surface, &mut self.e, &mut self.h);
        let angular = -2.0 * PI * self.frequency;
        let weight = self.every as f64;
        let phase_e = Complex::cis(angular * times.e) * Complex::new(weight, 0.0);
        let phase_h = Complex::cis(angular * times.h) * Complex::new(weight, 0.0);
        for (sum, &value) in self.sums_e.iter_mut().zip(&self.e) {
            *sum += phase_e * value;
        }
        for (sum, &value) in self.sums_h.iter_mut().zip(&self.h) {
            *sum += phase_h * value;
        }
        self.spectrum += phase_e * signal;
    }

    /// Joins the run that stepped the imaginary part of the field.
    pub fn join_imaginary(&mut self, other: &FarRecording) {
        super::spectral::join(&mut self.sums_e, &other.sums_e);
        super::spectral::join(&mut self.sums_h, &other.sums_h);
    }

    /// Takes `other`'s transforms, of a run driven by another tone.
    pub fn adopt(&mut self, other: &FarRecording) {
        self.sums_e.clone_from(&other.sums_e);
        self.sums_h.clone_from(&other.sums_h);
        self.spectrum = other.spectrum;
    }

    /// The far field, with `powers` the run's drives' at its frequency.
    pub fn finish(
        &self,
        huygens: &Huygens,
        dimension: Dimension,
        powers: FarPowers,
    ) -> OutputData<Array> {
        let unit = |sums: &[Complex]| -> Vec<Complex> {
            sums.iter()
                .map(|&sum| {
                    if self.spectrum.abs() > 0.0 {
                        sum / self.spectrum
                    } else {
                        Complex::ZERO
                    }
                })
                .collect()
        };
        let pattern = pattern(
            huygens,
            (&unit(&self.sums_e), &unit(&self.sums_h)),
            self.frequency,
            dimension,
            self.step,
        );
        OutputData::FarField(pattern.data(self.frequency, huygens.medium, powers))
    }
}

/// What a run's drives bring in at a far field's frequency, per unit of
/// its signal.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FarPowers {
    /// What ports bring in, W (W/m in 2D).
    pub stimulated: Option<f64>,
    /// What ports and sources deliver to the structure.
    pub accepted: Option<f64>,
    /// A plane wave's E, V/m.
    pub incident: Option<f64>,
}

/// A far field over its directions.
#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    pub dimension: Dimension,
    /// The axes of the walls it leans on.
    pub walls: Vec<usize>,
    pub theta: Vec<f64>,
    pub phi: Vec<f64>,
    /// `[theta, phi]`, row by row.
    pub e_theta: Vec<Complex>,
    pub e_phi: Vec<Complex>,
}

/// The directions of a pattern of step `step`, rad, the nearest that
/// divides the range: θ 0 to π both ends and φ 0 to 2π without it in 3D;
/// θ 0 to 2π without it and φ 0 in 2D.
pub fn directions(dimension: Dimension, step: f64) -> (Vec<f64>, Vec<f64>) {
    let step = if step > 0.0 {
        step.min(PI / 2.0)
    } else {
        DEFAULT_STEP
    };
    let around = ((2.0 * PI / step).round() as usize).max(4);
    let ring: Vec<f64> = (0..around)
        .map(|i| 2.0 * PI * i as f64 / around as f64)
        .collect();
    match dimension {
        Dimension::Three => {
            let half = ((PI / step).round() as usize).max(2);
            let theta = (0..=half).map(|i| PI * i as f64 / half as f64).collect();
            (theta, ring)
        }
        _ => (ring, vec![0.0]),
    }
}

/// The unit vectors r̂, θ̂ and φ̂ of direction (θ, φ).
fn basis(theta: f64, phi: f64) -> [[f64; 3]; 3] {
    let (st, ct) = theta.sin_cos();
    let (sp, cp) = phi.sin_cos();
    [
        [st * cp, st * sp, ct],
        [ct * cp, ct * sp, -st],
        [-sp, cp, 0.0],
    ]
}

/// A source of the transform: where it is, and its electric and magnetic
/// currents.
type Source = ([f64; 3], [Complex; 3], [Complex; 3]);

/// The surface's currents for unit-signal phasors `e` and `h` of its
/// terms, with the images of its walls.
fn sources(huygens: &Huygens, (e, h): (&[Complex], &[Complex])) -> Vec<Source> {
    let scaled = |term: &HuygensTerm, value: Complex| term.current.map(|c| value * c);
    let mut all: Vec<Source> = huygens
        .electric
        .iter()
        .zip(e)
        .map(|(term, &value)| (term.at, [Complex::ZERO; 3], scaled(term, value)))
        .chain(
            huygens
                .magnetic
                .iter()
                .zip(h)
                .map(|(term, &value)| (term.at, scaled(term, value), [Complex::ZERO; 3])),
        )
        .collect();
    for mirror in &huygens.mirrors {
        let images: Vec<Source> = all
            .iter()
            .map(|&(mut at, mut j, mut m)| {
                let axis = mirror.axis;
                at[axis] = 2.0 * mirror.at - at[axis];
                j[axis] = j[axis] * -1.0;
                m[axis] = m[axis] * -1.0;
                let negated = if mirror.electric { &mut j } else { &mut m };
                for value in negated.iter_mut() {
                    *value = *value * -1.0;
                }
                (at, j, m)
            })
            .collect();
        all.extend(images);
    }
    all
}

/// The far field of a surface's unit-signal phasors at `frequency`.
pub fn pattern(
    huygens: &Huygens,
    phasors: (&[Complex], &[Complex]),
    frequency: f64,
    dimension: Dimension,
    step: f64,
) -> Pattern {
    let (eps, mu) = huygens.medium;
    let k = 2.0 * PI * frequency * (eps * mu).sqrt() / C0;
    let eta = ETA0 * (mu / eps).sqrt();
    let factor = match dimension {
        Dimension::Three => Complex::new(0.0, -k / (4.0 * PI)),
        _ => Complex::cis(PI / 4.0) * Complex::new(-(k / (8.0 * PI)).sqrt(), 0.0),
    };
    let sources = sources(huygens, phasors);
    let (theta, phi) = directions(dimension, step);
    let directions: Vec<(f64, f64)> = theta
        .iter()
        .flat_map(|&theta| phi.iter().map(move |&phi| (theta, phi)))
        .collect();
    // Directions into a wall see no field.
    let blocked = |r: [f64; 3]| {
        huygens.mirrors.iter().any(|mirror| {
            let along = r[mirror.axis];
            if mirror.min {
                along < -1e-12
            } else {
                along > 1e-12
            }
        })
    };
    let field = |&(theta, phi): &(f64, f64)| -> (Complex, Complex) {
        let [r, t, p] = basis(theta, phi);
        if blocked(r) {
            return (Complex::ZERO, Complex::ZERO);
        }
        let mut n = [Complex::ZERO; 3];
        let mut l = [Complex::ZERO; 3];
        for (at, j, m) in &sources {
            let phase = Complex::cis(k * (r[0] * at[0] + r[1] * at[1] + r[2] * at[2]));
            for axis in 0..3 {
                n[axis] += j[axis] * phase;
                l[axis] += m[axis] * phase;
            }
        }
        let dot = |v: [Complex; 3], u: [f64; 3]| v[0] * u[0] + v[1] * u[1] + v[2] * u[2];
        let (n_t, n_p) = (dot(n, t), dot(n, p));
        let (l_t, l_p) = (dot(l, t), dot(l, p));
        let eta = Complex::new(eta, 0.0);
        (
            factor * (l_p + eta * n_t),
            factor * (l_t - eta * n_p) * -1.0,
        )
    };
    let threads = std::thread::available_parallelism()
        .map_or(1, |count| count.get())
        .min(directions.len().max(1));
    let chunk = directions.len().div_ceil(threads.max(1)).max(1);
    let fields: Vec<(Complex, Complex)> = std::thread::scope(|scope| {
        let handles: Vec<_> = directions
            .chunks(chunk)
            .map(|part| scope.spawn(|| part.iter().map(field).collect::<Vec<_>>()))
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| handle.join().expect("a far-field thread panicked"))
            .collect()
    });
    let (e_theta, e_phi) = fields.into_iter().unzip();
    Pattern {
        dimension,
        walls: huygens.mirrors.iter().map(|mirror| mirror.axis).collect(),
        theta,
        phi,
        e_theta,
        e_phi,
    }
}

impl Pattern {
    /// The radiation intensity in each direction, W/sr (W/m per radian in
    /// 2D), for wave impedance `eta`.
    fn intensity(&self, eta: f64) -> Vec<f64> {
        self.e_theta
            .iter()
            .zip(&self.e_phi)
            .map(|(a, b)| (a.abs().powi(2) + b.abs().powi(2)) / (2.0 * eta))
            .collect()
    }

    /// The power `intensity` carries: over the sphere by the trapezoid rule
    /// in θ, or around the circle in 2D. The field ends at a wall's plane,
    /// so directions along it count half, as the ends of a trapezoid do.
    fn power(&self, intensity: &[f64]) -> f64 {
        let columns = self.phi.len();
        let along_wall = |theta: f64, phi: f64| {
            let [r, _, _] = basis(theta, phi);
            self.walls.iter().any(|&axis| r[axis].abs() < 1e-9)
        };
        let mut sum = 0.0;
        for (i, &theta) in self.theta.iter().enumerate() {
            for (j, &phi) in self.phi.iter().enumerate() {
                let mut weight = if along_wall(theta, phi) { 0.5 } else { 1.0 };
                if self.dimension == Dimension::Three {
                    if i == 0 || i == self.theta.len() - 1 {
                        weight *= 0.5;
                    }
                    weight *= theta.sin();
                }
                sum += weight * intensity[i * columns + j];
            }
        }
        match self.dimension {
            Dimension::Three => {
                sum * PI / (self.theta.len() - 1) as f64 * 2.0 * PI / columns as f64
            }
            _ => sum * 2.0 * PI / self.theta.len() as f64,
        }
    }

    pub fn data(self, frequency: f64, (eps, mu): (f64, f64), powers: FarPowers) -> FarField<Array> {
        let eta = ETA0 * (mu / eps).sqrt();
        let intensity = self.intensity(eta);
        let radiated = self.power(&intensity);
        let sphere = match self.dimension {
            Dimension::Three => 4.0 * PI,
            _ => 2.0 * PI,
        };
        let shape = vec![self.theta.len(), self.phi.len()];
        let ratio = |unit: &str, over: f64| {
            let values = intensity
                .iter()
                .map(|&u| if over > 0.0 { sphere * u / over } else { 0.0 })
                .collect();
            Array::new(shape.clone(), unit, ArrayData::Real(values))
        };
        let (field_unit, rcs_unit) = match self.dimension {
            Dimension::Three => ("V", "m^2"),
            _ => ("V/m^0.5", "m"),
        };
        let complex = |values: Vec<Complex>| {
            Array::new(shape.clone(), field_unit, ArrayData::Complex(values))
        };
        let rcs = powers.incident.filter(|&e| e > 0.0).map(|e| {
            let values = intensity
                .iter()
                .map(|&u| sphere * 2.0 * eta * u / (e * e))
                .collect();
            Array::new(shape.clone(), rcs_unit, ArrayData::Real(values))
        });
        FarField {
            frequency,
            directivity: ratio("", radiated),
            radiated_power: radiated,
            accepted_power: powers.accepted,
            gain: powers.accepted.map(|power| ratio("", power)),
            stimulated_power: powers.stimulated,
            realized_gain: powers.stimulated.map(|power| ratio("", power)),
            rcs,
            theta: Array::real("rad", self.theta),
            phi: Array::real("rad", self.phi),
            e_theta: complex(self.e_theta),
            e_phi: complex(self.e_phi),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small electric dipole along z: J dl at the origin, as one term
    /// of a surface that is only it.
    fn dipole() -> Huygens {
        Huygens {
            magnetic: vec![HuygensTerm {
                at: [0.0; 3],
                current: [0.0, 0.0, 1e-3],
            }],
            medium: (1.0, 1.0),
            ..Huygens::default()
        }
    }

    #[test]
    fn a_short_dipole_radiates_as_sin_theta_with_directivity_one_and_a_half() {
        let frequency = 1e9;
        let pattern = pattern(
            &dipole(),
            (&[], &[Complex::new(1.0, 0.0)]),
            frequency,
            Dimension::Three,
            2.0f64.to_radians(),
        );
        let data = pattern.data(frequency, (1.0, 1.0), FarPowers::default());
        let ArrayData::Real(directivity) = &data.directivity.data else {
            panic!("directivity is real");
        };
        let peak = directivity.iter().copied().fold(0.0, f64::max);
        assert!((peak - 1.5).abs() < 2e-3, "peak directivity {peak}");
        // r E_θ = jkη I dl sin θ / (4π) at θ = 90°.
        let k = 2.0 * PI * frequency / C0;
        let expected = k * ETA0 * 1e-3 / (4.0 * PI);
        let ArrayData::Complex(e_theta) = &data.e_theta.data else {
            panic!("E_θ is complex");
        };
        let columns = data.phi.shape[0];
        let equator = e_theta[45 * columns];
        assert!((equator.abs() - expected).abs() < 1e-9 * expected);
        assert!(equator.im > 0.0 && equator.re.abs() < 1e-12 * expected);
        // Radiated power η k² (I dl)² / (12π).
        let power = ETA0 * k * k * 1e-6 / (12.0 * PI);
        assert!((data.radiated_power - power).abs() < 2e-3 * power);
    }

    #[test]
    fn a_dipole_over_an_electric_wall_doubles_its_field_above_it() {
        let frequency = 1e9;
        let mut huygens = dipole();
        // Just above the wall, the image is in phase.
        huygens.magnetic[0].at = [0.0, 0.0, 1e-6];
        huygens.mirrors.push(Mirror {
            axis: 2,
            at: 0.0,
            electric: true,
            min: true,
        });
        let pattern = pattern(
            &huygens,
            (&[], &[Complex::new(1.0, 0.0)]),
            frequency,
            Dimension::Three,
            10.0f64.to_radians(),
        );
        let columns = pattern.phi.len();
        let k = 2.0 * PI * frequency / C0;
        let single = k * ETA0 * 1e-3 / (4.0 * PI);
        // θ = 60°, above; θ = 120°, behind the wall.
        let above = pattern.e_theta[6 * columns].abs();
        let expected = 2.0 * single * 60f64.to_radians().sin();
        assert!(
            (above - expected).abs() < 1e-3 * expected,
            "{above} {expected}"
        );
        assert_eq!(pattern.e_theta[12 * columns], Complex::ZERO);
    }
}
