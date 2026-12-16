//! The SPICE level-1 junction diode at a temperature, with a shunt
//! conductance across the junction: its current, junction charge and the
//! energy that charge stores, for one diode. A capacitance across the whole
//! diode is the element's: the sheet steps it with the node.
//!
//! The exponentials continue as straight lines beyond e⁸⁰, so no voltage a
//! Newton iteration tries overflows. The breakdown current is added
//! smoothly, −IBV (e^(−(V+BV)/nVt) − e^(−BV/nVt)), so it is 0 at V = 0.
//! The transit time stores the charge of the forward current only.

use crate::data::element::DiodeBias;

/// k/q, V/K.
const BOLTZMANN_PER_CHARGE: f64 = 1.380_649e-23 / 1.602_176_634e-19;

/// Where the exponentials turn linear.
const LIMIT: f64 = 80.0;

/// One diode's parameters at one time, SI.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Diode {
    pub saturation_current: f64,
    pub emission_coefficient: f64,
    pub series_resistance: f64,
    pub junction_capacitance: f64,
    pub junction_potential: f64,
    pub grading_coefficient: f64,
    pub depletion_coefficient: f64,
    pub transit_time: f64,
    pub breakdown_voltage: Option<f64>,
    pub breakdown_current: f64,
    /// K.
    pub temperature: f64,
    pub shunt_conductance: f64,
    pub parallel_capacitance: f64,
}

impl Default for Diode {
    /// SPICE's defaults.
    fn default() -> Self {
        Self {
            saturation_current: 1e-14,
            emission_coefficient: 1.0,
            series_resistance: 0.0,
            junction_capacitance: 0.0,
            junction_potential: 1.0,
            grading_coefficient: 0.5,
            depletion_coefficient: 0.5,
            transit_time: 0.0,
            breakdown_voltage: None,
            breakdown_current: 1e-3,
            temperature: 300.15,
            shunt_conductance: 0.0,
            parallel_capacitance: 0.0,
        }
    }
}

/// e^x, continued linearly beyond `LIMIT`.
fn exp(x: f64) -> f64 {
    if x <= LIMIT {
        x.exp()
    } else {
        LIMIT.exp() * (1.0 + x - LIMIT)
    }
}

/// The derivative of [`exp`].
fn exp_slope(x: f64) -> f64 {
    x.min(LIMIT).exp()
}

/// ∫₀ˣ [`exp`] − 1.
fn exp_integral(x: f64) -> f64 {
    if x <= LIMIT {
        x.exp_m1() - x
    } else {
        let d = x - LIMIT;
        LIMIT.exp_m1() - LIMIT + LIMIT.exp() * (d + d * d / 2.0) - d
    }
}

impl Diode {
    /// n·kT/q, V.
    pub fn thermal(&self) -> f64 {
        self.emission_coefficient * BOLTZMANN_PER_CHARGE * self.temperature
    }

    /// The forward current IS (e^(V/nVt) − 1) and its derivative.
    fn forward(&self, v: f64) -> (f64, f64) {
        let vt = self.thermal();
        let x = v / vt;
        (
            self.saturation_current * (exp(x) - 1.0),
            self.saturation_current * exp_slope(x) / vt,
        )
    }

    /// The junction's current, A, and conductance, S, at junction voltage
    /// `v`, its shunt conductance included.
    pub fn current(&self, v: f64) -> (f64, f64) {
        let (mut current, mut conductance) = self.forward(v);
        current += self.shunt_conductance * v;
        conductance += self.shunt_conductance;
        if let Some(bv) = self.breakdown_voltage {
            let vt = self.thermal();
            let x = -(v + bv) / vt;
            current -= self.breakdown_current * (exp(x) - (-bv / vt).exp());
            conductance += self.breakdown_current * exp_slope(x) / vt;
        }
        (current, conductance)
    }

    /// The edge of the depletion capacitance's power law, FC·VJ, and
    /// SPICE's F2 and F3 for the linear part beyond.
    fn depletion(&self) -> (f64, f64, f64) {
        let (fc, m) = (self.depletion_coefficient, self.grading_coefficient);
        (
            fc * self.junction_potential,
            (1.0 - fc).powf(1.0 + m),
            1.0 - fc * (1.0 + m),
        )
    }

    /// The depletion charge, C, and capacitance, F.
    fn depletion_charge(&self, v: f64) -> (f64, f64) {
        let (cjo, vj, m) = (
            self.junction_capacitance,
            self.junction_potential,
            self.grading_coefficient,
        );
        if cjo == 0.0 {
            return (0.0, 0.0);
        }
        let power = |v: f64| {
            let u = 1.0 - v / vj;
            (
                cjo * vj / (1.0 - m) * (1.0 - u.powf(1.0 - m)),
                cjo * u.powf(-m),
            )
        };
        let (edge, f2, f3) = self.depletion();
        if v < edge {
            power(v)
        } else {
            let (q, _) = power(edge);
            (
                q + cjo / f2 * (f3 * (v - edge) + m / (2.0 * vj) * (v * v - edge * edge)),
                cjo / f2 * (f3 + m * v / vj),
            )
        }
    }

    /// The energy the depletion charge stores, ∫₀ᵛ v C dv, J.
    fn depletion_energy(&self, v: f64) -> f64 {
        let (cjo, vj, m) = (
            self.junction_capacitance,
            self.junction_potential,
            self.grading_coefficient,
        );
        if cjo == 0.0 {
            return 0.0;
        }
        let power = |v: f64| {
            let u = 1.0 - v / vj;
            cjo * vj
                * vj
                * ((1.0 - u.powf(1.0 - m)) / (1.0 - m) - (1.0 - u.powf(2.0 - m)) / (2.0 - m))
        };
        let (edge, f2, f3) = self.depletion();
        if v < edge {
            power(v)
        } else {
            power(edge)
                + cjo / f2
                    * (f3 * (v * v - edge * edge) / 2.0
                        + m / (3.0 * vj) * (v.powi(3) - edge.powi(3)))
        }
    }

    /// The junction's charge, C, and capacitance, F: depletion and
    /// diffusion.
    pub fn charge(&self, v: f64) -> (f64, f64) {
        let (q, c) = self.depletion_charge(v);
        let (current, conductance) = self.forward(v);
        (
            q + self.transit_time * current,
            c + self.transit_time * conductance,
        )
    }

    /// The energy the junction's charge stores at `v`, J: ∫₀ᵛ v dq.
    pub fn energy(&self, v: f64) -> f64 {
        let vt = self.thermal();
        let (current, _) = self.forward(v);
        // ∫₀ᵛ v TT dI = TT (v I − ∫₀ᵛ I dv).
        let integral = self.saturation_current * vt * exp_integral(v / vt);
        self.depletion_energy(v) + self.transit_time * (v * current - integral)
    }
}

impl Diode {
    /// The junction voltage at which `bias` holds, V: the current through
    /// the diode, or the voltage across it with its series resistance.
    /// Both grow with the junction voltage, so a bracket widened from 0
    /// and bisection find it, if any junction voltage gives it.
    pub fn operating_point(&self, bias: DiodeBias<f64>) -> Result<f64, String> {
        let target = match bias {
            DiodeBias::Current(value) | DiodeBias::Voltage(value) => value,
        };
        let at = |v: f64| match bias {
            DiodeBias::Current(_) => self.current(v).0,
            DiodeBias::Voltage(_) => v + self.series_resistance * self.current(v).0,
        };
        let (mut lo, mut hi) = (-1.0, 1.0);
        let mut widened = 0;
        while at(lo) > target || at(hi) < target {
            if at(lo) > target {
                lo *= 2.0;
            }
            if at(hi) < target {
                hi *= 2.0;
            }
            widened += 1;
            if widened > 60 {
                return Err(match bias {
                    DiodeBias::Current(current) => format!(
                        "no junction voltage carries a bias current of {current} A; without \
                         breakdown or a shunt conductance a diode carries no less than −IS"
                    ),
                    DiodeBias::Voltage(voltage) => {
                        format!("no junction voltage gives a bias voltage of {voltage} V")
                    }
                });
            }
        }
        for _ in 0..200 {
            let mid = (lo + hi) / 2.0;
            if at(mid) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        Ok((lo + hi) / 2.0)
    }
}

/// A diode around an operating point: its current, charge and energy as
/// changes from their values at junction voltage `at`, for runs in
/// deviations from a bias point.
#[derive(Debug, Clone, Copy)]
pub(super) struct Biased<'a> {
    pub diode: &'a Diode,
    pub at: f64,
}

impl Biased<'_> {
    pub fn series_resistance(&self) -> f64 {
        self.diode.series_resistance
    }

    pub fn current(&self, v: f64) -> (f64, f64) {
        let (current, conductance) = self.diode.current(self.at + v);
        (current - self.diode.current(self.at).0, conductance)
    }

    pub fn charge(&self, v: f64) -> (f64, f64) {
        let (charge, capacitance) = self.diode.charge(self.at + v);
        (charge - self.diode.charge(self.at).0, capacitance)
    }

    /// ∫₀ᵛ v′ dq(at + v′) = U(at + v) − U(at) − at·(q(at + v) − q(at)).
    pub fn energy(&self, v: f64) -> f64 {
        let (at, diode) = (self.at, self.diode);
        diode.energy(at + v) - diode.energy(at) - at * self.charge(v).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varactor() -> Diode {
        Diode {
            saturation_current: 2e-9,
            emission_coefficient: 1.05,
            junction_capacitance: 1.2e-12,
            junction_potential: 0.7,
            grading_coefficient: 0.45,
            depletion_coefficient: 0.5,
            transit_time: 3e-9,
            breakdown_voltage: Some(15.0),
            breakdown_current: 1e-5,
            ..Diode::default()
        }
    }

    #[test]
    fn derivatives_match_the_values() {
        let diode = varactor();
        for v in [
            -20.0, -15.0, -3.0, -0.2, 0.0, 0.1, 0.35, 0.36, 0.6, 2.0, 4.0,
        ] {
            let h = 1e-6;
            let (i1, _) = diode.current(v + h);
            let (i0, g) = diode.current(v - h);
            let slope = (i1 - i0) / (2.0 * h);
            let (_, g_mid) = diode.current(v);
            assert!(
                (slope - g_mid).abs() <= 1e-5 * g_mid.abs() + 1e-15,
                "{v}: {slope} {g}"
            );
            let (q1, _) = diode.charge(v + h);
            let (q0, _) = diode.charge(v - h);
            let (_, c) = diode.charge(v);
            let slope = (q1 - q0) / (2.0 * h);
            assert!(
                (slope - c).abs() <= 1e-5 * c.abs() + 1e-18,
                "{v}: {slope} {c}"
            );
            // dU/dv = v C.
            let slope = (diode.energy(v + h) - diode.energy(v - h)) / (2.0 * h);
            assert!(
                (slope - v * c).abs() <= 1e-5 * (v * c).abs() + 1e-18,
                "{v}: {slope} {}",
                v * c
            );
        }
    }

    #[test]
    fn a_biased_diode_counts_from_its_operating_point() {
        let diode = varactor();
        for at in [-2.0, 0.0, 0.4] {
            let biased = Biased { diode: &diode, at };
            assert_eq!(biased.current(0.0).0, 0.0);
            assert_eq!(biased.charge(0.0).0, 0.0);
            assert_eq!(biased.energy(0.0), 0.0);
            for v in [-0.3, -0.01, 0.02, 0.2] {
                let h = 1e-6;
                let (_, c) = biased.charge(v);
                let slope = (biased.energy(v + h) - biased.energy(v - h)) / (2.0 * h);
                assert!(
                    (slope - v * c).abs() <= 1e-5 * (v * c).abs() + 1e-18,
                    "{at} {v}"
                );
                assert!(biased.energy(v) > 0.0, "{at} {v}");
            }
        }
    }

    #[test]
    fn temperature_sets_the_thermal_voltage_and_the_shunt_adds_its_current() {
        let warm = Diode {
            saturation_current: 1e-9,
            temperature: 400.0,
            shunt_conductance: 1e-3,
            ..Diode::default()
        };
        let vt = BOLTZMANN_PER_CHARGE * 400.0;
        for v in [-5.0, -0.3, 0.0, 0.2, 0.5] {
            let (current, conductance) = warm.current(v);
            let expected = 1e-9 * (v / vt).exp_m1() + 1e-3 * v;
            assert!(
                (current - expected).abs() <= 1e-12 * expected.abs() + 1e-24,
                "{v}"
            );
            let slope = 1e-9 * (v / vt).exp() / vt + 1e-3;
            assert!((conductance - slope).abs() <= 1e-12 * slope, "{v}");
        }
        // A shunt lets a bias draw any reverse current.
        let v = warm.operating_point(DiodeBias::Current(-1e-3)).unwrap();
        assert!((warm.current(v).0 + 1e-3).abs() < 1e-12, "{v}");
    }

    #[test]
    fn operating_points_hold_their_bias() {
        let diode = Diode {
            series_resistance: 10.0,
            ..varactor()
        };
        for current in [1e-6, 2e-5, 1e-2, -1e-9, -5e-5] {
            let v = diode.operating_point(DiodeBias::Current(current)).unwrap();
            assert!(
                (diode.current(v).0 - current).abs() < 1e-12 * (1.0 + current.abs()),
                "{current}"
            );
        }
        for voltage in [-20.0, -3.0, 0.0, 0.5, 1.5] {
            let v = diode.operating_point(DiodeBias::Voltage(voltage)).unwrap();
            let across = v + diode.series_resistance * diode.current(v).0;
            assert!((across - voltage).abs() < 1e-9, "{voltage}: {across}");
        }
        // Without breakdown, no junction voltage draws more than IS backwards.
        let plain = Diode::default();
        assert!(plain.operating_point(DiodeBias::Current(-1e-9)).is_err());
    }

    #[test]
    fn values_follow_spice_at_rest_and_in_breakdown() {
        let diode = varactor();
        assert_eq!(diode.current(0.0).0, 0.0);
        assert_eq!(diode.charge(0.0).0, 0.0);
        assert_eq!(diode.energy(0.0), 0.0);
        // Zero-bias capacitance: CJO plus TT times the conductance.
        let g0 = 2e-9 / (1.05 * BOLTZMANN_PER_CHARGE * 300.15);
        assert!((diode.charge(0.0).1 - (1.2e-12 + 3e-9 * g0)).abs() < 1e-24);
        // At −BV the breakdown gives IBV, less what IS leaks.
        let (current, _) = diode.current(-15.0);
        assert!((current + 1e-5 + 2e-9).abs() < 1e-12, "{current}");
        // The stored energy is never negative.
        for v in [-30.0, -1.0, -0.01, 0.01, 0.5, 1.0, 5.0] {
            assert!(diode.energy(v) > 0.0, "{v}");
        }
        // Far beyond the limit, values stay finite.
        let (current, conductance) = diode.current(1e3);
        assert!(current.is_finite() && conductance.is_finite());
    }
}
