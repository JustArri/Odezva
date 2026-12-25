//! Closed-form transmission lines on boards: a line's impedance from its
//! sizes, its width from an impedance, and its effective permittivity
//! ([design](../../../book/src/design/hf-pcb-editor.md#widths-from-impedance)).
//!
//! Lengths are in any one unit, the same for every argument; a width comes
//! back in it. Impedances are in Ω. A thickness left out is 0.

use crate::Real;
use std::f64::consts::{E, PI};

/// The wave impedance of free space, Ω.
const ETA_0: Real = 376.730_313_668;

/// The complete elliptic integral of the first kind K(k), by the
/// arithmetic–geometric mean, given k′ = √(1 − k²), which keeps K(k′)
/// accurate where k is near 0.
fn elliptic_k_of(complement: Real) -> Real {
    let (mut a, mut b) = (1.0, complement);
    for _ in 0..64 {
        if (a - b).abs() <= 1e-15 * a {
            break;
        }
        (a, b) = ((a + b) / 2.0, (a * b).sqrt());
    }
    PI / (2.0 * a)
}

/// K(k)/K(k′).
fn k_ratio(k: Real) -> Real {
    let complement = (1.0 - k * k).max(0.0).sqrt();
    elliptic_k_of(complement) / elliptic_k_of(k)
}

/// The free-space impedance of a microstrip of width ratio `u` = w/h.
fn microstrip_air(u: Real) -> Real {
    let f = 6.0 + (2.0 * PI - 6.0) * (-(30.666 / u).powf(0.7528)).exp();
    ETA_0 / (2.0 * PI) * (f / u + (1.0 + 4.0 / (u * u)).sqrt()).ln()
}

/// A microstrip's effective permittivity at width ratio `u`, no
/// thickness (Hammerstad–Jensen).
fn microstrip_eps(u: Real, er: Real) -> Real {
    let a = 1.0
        + ((u.powi(4) + (u / 52.0).powi(2)) / (u.powi(4) + 0.432)).ln() / 49.0
        + (1.0 + (u / 18.1).powi(3)).ln() / 18.7;
    let b = 0.564 * ((er - 0.9) / (er + 3.0)).powf(0.053);
    (er + 1.0) / 2.0 + (er - 1.0) / 2.0 * (1.0 + 10.0 / u).powf(-a * b)
}

/// A microstrip's impedance and effective permittivity, with Hammerstad
/// and Jensen's widening for thickness.
fn microstrip(w: Real, h: Real, er: Real, t: Real) -> (Real, Real) {
    let u = w / h;
    let (u1, ur) = if t > 0.0 {
        let tn = t / h;
        let coth = 1.0 / (6.517 * u).sqrt().tanh();
        let du1 = tn / PI * (1.0 + 4.0 * E / (tn * coth * coth)).ln();
        let dur = 0.5 * (1.0 + 1.0 / (er - 1.0).max(0.0).sqrt().cosh()) * du1;
        (u + du1, u + dur)
    } else {
        (u, u)
    };
    let eps = microstrip_eps(ur, er) * (microstrip_air(u1) / microstrip_air(ur)).powi(2);
    (microstrip_air(ur) / microstrip_eps(ur, er).sqrt(), eps)
}

/// A coplanar waveguide's widths and gap, widened for thickness `t`.
fn cpw_ks(w: Real, gap: Real, t: Real) -> (Real, Real, Real) {
    if t > 0.0 && w > 0.0 {
        let delta = 1.25 * t / PI * (1.0 + (4.0 * PI * w / t).ln());
        let (we, ge) = (w + delta, (gap - delta / 2.0).max(gap * 1e-3));
        (we / (we + 2.0 * ge), we, ge)
    } else {
        (w / (w + 2.0 * gap), w, gap)
    }
}

/// A coplanar waveguide's impedance and effective permittivity: on a
/// substrate of height `h`, with a ground plane under it when `grounded`
/// (conformal mapping, as in Simons).
fn cpw(w: Real, gap: Real, h: Real, er: Real, t: Real, grounded: bool) -> (Real, Real) {
    let (k0, we, ge) = cpw_ks(w, gap, t);
    let r0 = k_ratio(k0);
    let arg = |x: Real| PI * x / (4.0 * h);
    if grounded {
        let k3 = arg(we).tanh() / arg(we + 2.0 * ge).tanh();
        let r3 = k_ratio(k3);
        let eps = (1.0 + er * r3 / r0) / (1.0 + r3 / r0);
        (60.0 * PI / eps.sqrt() / (r0 + r3), eps)
    } else {
        let k1 = arg(we).sinh() / arg(we + 2.0 * ge).sinh();
        let mut eps = 1.0 + (er - 1.0) / 2.0 * k_ratio(k1) / r0;
        if t > 0.0 {
            eps -= 0.7 * (eps - 1.0) * t / gap / (r0 + 0.7 * t / gap);
        }
        (30.0 * PI / eps.sqrt() / r0, eps)
    }
}

/// A stripline centered between grounds `b` apart (Wheeler, with
/// thickness).
fn stripline(w: Real, b: Real, er: Real, t: Real) -> Real {
    let x = (t / b).clamp(0.0, 0.999);
    let mut w = w;
    if x > 0.0 {
        let m = 2.0 / (1.0 + 2.0 / 3.0 * x / (1.0 - x));
        let dw = x / (PI * (1.0 - x))
            * (1.0
                - 0.5 * ((x / (2.0 - x)).powi(2) + (0.0796 * x / (w / b + 1.1 * x)).powf(m)).ln())
            * (b - t);
        w += dw;
    }
    let r = (b - t) / w;
    let a = 8.0 / PI * r;
    30.0 / er.sqrt() * (1.0 + 4.0 / PI * r * (a + (a * a + 6.27).sqrt())).ln()
}

/// A stripline `h1` from one ground and `h2` from the other: two centered
/// striplines in parallel.
fn stripline_offset(w: Real, h1: Real, h2: Real, er: Real, t: Real) -> Real {
    let z1 = stripline(w, 2.0 * h1 + t, er, t);
    let z2 = stripline(w, 2.0 * h2 + t, er, t);
    2.0 * z1 * z2 / (z1 + z2)
}

/// An edge-coupled stripline's odd and even impedances, no thickness
/// (Cohn).
fn coupled_stripline(w: Real, s: Real, b: Real, er: Real) -> (Real, Real) {
    let a = (PI * w / (2.0 * b)).tanh();
    let c = (PI * (w + s) / (2.0 * b)).tanh();
    let z = |k: Real| 30.0 * PI / er.sqrt() / k_ratio(k);
    (z(a / c), z(a * c))
}

/// An edge-coupled microstrip's odd and even impedances, no thickness,
/// from its capacitances (Garg and Bahl). Their formulas hold to a gap of
/// 2h; past it the pair's difference from a single line decays as a
/// quasi-static solve shows, so that lines far apart are single lines.
fn coupled_microstrip(w: Real, s: Real, h: Real, er: Real) -> (Real, Real) {
    let reach = 2.0 * h;
    if s <= reach {
        return garg_bahl(w, s, h, er);
    }
    let single = microstrip(w, h, er, 0.0).0;
    let (odd, even) = garg_bahl(w, reach, h, er);
    let fade = (-0.6 * (s - reach) / h).exp();
    (
        single + (odd - single) * fade,
        single + (even - single) * fade,
    )
}

fn garg_bahl(w: Real, s: Real, h: Real, er: Real) -> (Real, Real) {
    const C0: Real = 299_792_458.0;
    const EPS_0: Real = 8.854_187_812_8e-12;
    let capacitances = |er: Real| {
        let (z0, eps) = microstrip(w, h, er, 0.0);
        let cp = EPS_0 * er * w / h;
        let cf = 0.5 * (eps.sqrt() / (C0 * z0) - cp);
        let a = (-0.1 * (2.33 - 2.53 * w / h).exp()).exp();
        let cf_even = cf / (1.0 + a * h / s * (8.0 * s / h).tanh()) * (er / eps).powf(0.25);
        let k = (s / h) / (s / h + 2.0 * w / h);
        let cga = EPS_0 / k_ratio(k);
        let cgd = EPS_0 * er / PI * (1.0 / (PI * s / (4.0 * h)).tanh()).ln()
            + 0.65 * cf * (0.02 * er.sqrt() / (s / h) + 1.0 - 1.0 / (er * er));
        (cp + cf + cga + cgd, cp + cf + cf_even)
    };
    let (odd, even) = capacitances(er);
    let (odd_air, even_air) = capacitances(1.0);
    let z = |c: Real, air: Real| 1.0 / (C0 * (c * air).sqrt());
    (z(odd, odd_air), z(even, even_air))
}

/// The width at which `impedance`, falling as the width grows, gives
/// `target`, searched from `scale`/10⁴ to 10⁴·`scale`; NaN where none
/// does.
fn width_for(target: Real, scale: Real, impedance: impl Fn(Real) -> Real) -> Real {
    if !(target > 0.0 && target.is_finite()) {
        return Real::NAN;
    }
    let z = |log: Real| impedance(log.exp());
    // The widest step down through the target, among widths a decade
    // apart and finer; a formula may not hold at the extremes.
    let (first, last) = ((scale * 1e-4).ln(), (scale * 1e4).ln());
    let steps = 400;
    let at = |k: usize| first + (last - first) * k as Real / steps as Real;
    let Some(k) = (0..steps)
        .rev()
        .find(|&k| z(at(k)) >= target && z(at(k + 1)) <= target)
    else {
        return Real::NAN;
    };
    let (mut low, mut high) = (at(k), at(k + 1));
    for _ in 0..200 {
        let middle = (low + high) / 2.0;
        if z(middle) > target {
            low = middle;
        } else {
            high = middle;
        }
        if high - low < 1e-13 {
            break;
        }
    }
    ((low + high) / 2.0).exp()
}

/// Whether every size is positive and finite, and εr at least 1.
fn sane(sizes: &[Real], er: Real) -> bool {
    sizes.iter().all(|v| *v > 0.0 && v.is_finite()) && er >= 1.0 && er.is_finite()
}

/// The board line functions, by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineFunction {
    MicrostripZ,
    MicrostripW,
    EpsEffMicrostrip,
    CpwZ,
    CpwW,
    EpsEffCpw,
    CpwgZ,
    CpwgW,
    EpsEffCpwg,
    StriplineZ,
    StriplineW,
    StriplineOffsetZ,
    StriplineOffsetW,
    CoupledMicrostripZOdd,
    CoupledMicrostripZEven,
    CoupledMicrostripW,
    CoupledStriplineZOdd,
    CoupledStriplineZEven,
    CoupledStriplineW,
}

impl LineFunction {
    pub const ALL: [LineFunction; 19] = [
        Self::MicrostripZ,
        Self::MicrostripW,
        Self::EpsEffMicrostrip,
        Self::CpwZ,
        Self::CpwW,
        Self::EpsEffCpw,
        Self::CpwgZ,
        Self::CpwgW,
        Self::EpsEffCpwg,
        Self::StriplineZ,
        Self::StriplineW,
        Self::StriplineOffsetZ,
        Self::StriplineOffsetW,
        Self::CoupledMicrostripZOdd,
        Self::CoupledMicrostripZEven,
        Self::CoupledMicrostripW,
        Self::CoupledStriplineZOdd,
        Self::CoupledStriplineZEven,
        Self::CoupledStriplineW,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::MicrostripZ => "microstrip_z",
            Self::MicrostripW => "microstrip_w",
            Self::EpsEffMicrostrip => "eps_eff_microstrip",
            Self::CpwZ => "cpw_z",
            Self::CpwW => "cpw_w",
            Self::EpsEffCpw => "eps_eff_cpw",
            Self::CpwgZ => "cpwg_z",
            Self::CpwgW => "cpwg_w",
            Self::EpsEffCpwg => "eps_eff_cpwg",
            Self::StriplineZ => "stripline_z",
            Self::StriplineW => "stripline_w",
            Self::StriplineOffsetZ => "stripline_offset_z",
            Self::StriplineOffsetW => "stripline_offset_w",
            Self::CoupledMicrostripZOdd => "coupled_microstrip_z_odd",
            Self::CoupledMicrostripZEven => "coupled_microstrip_z_even",
            Self::CoupledMicrostripW => "coupled_microstrip_w",
            Self::CoupledStriplineZOdd => "coupled_stripline_z_odd",
            Self::CoupledStriplineZEven => "coupled_stripline_z_even",
            Self::CoupledStriplineW => "coupled_stripline_w",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == name)
    }

    /// The fewest and the most arguments: the last, a thickness, may be
    /// left out where there is one.
    pub fn argument_counts(self) -> (usize, usize) {
        match self {
            Self::MicrostripZ
            | Self::MicrostripW
            | Self::EpsEffMicrostrip
            | Self::StriplineZ
            | Self::StriplineW => (3, 4),
            Self::CpwZ
            | Self::CpwW
            | Self::EpsEffCpw
            | Self::CpwgZ
            | Self::CpwgW
            | Self::EpsEffCpwg
            | Self::StriplineOffsetZ
            | Self::StriplineOffsetW => (4, 5),
            Self::CoupledMicrostripZOdd
            | Self::CoupledMicrostripZEven
            | Self::CoupledMicrostripW
            | Self::CoupledStriplineZOdd
            | Self::CoupledStriplineZEven
            | Self::CoupledStriplineW => (4, 4),
        }
    }

    /// The value; NaN for sizes out of range or an impedance no width
    /// gives.
    pub fn evaluate(self, arguments: &[Real]) -> Real {
        let (fewest, most) = self.argument_counts();
        let mut a = [0.0; 5];
        a[..arguments.len().min(most)].copy_from_slice(&arguments[..arguments.len().min(most)]);
        if arguments.len() < fewest {
            return Real::NAN;
        }
        // A thickness is the last argument, and may not be negative.
        let t = if fewest < most { a[most - 1] } else { 0.0 };
        if t < 0.0 {
            return Real::NAN;
        }
        match self {
            Self::MicrostripZ | Self::EpsEffMicrostrip => {
                let [w, h, er, ..] = a;
                if !sane(&[w, h], er) {
                    return Real::NAN;
                }
                let (z, eps) = microstrip(w, h, er, t);
                if self == Self::MicrostripZ { z } else { eps }
            }
            Self::MicrostripW => {
                let [z0, h, er, ..] = a;
                if !sane(&[h], er) {
                    return Real::NAN;
                }
                width_for(z0, h, |w| microstrip(w, h, er, t).0)
            }
            Self::CpwZ | Self::EpsEffCpw | Self::CpwgZ | Self::EpsEffCpwg => {
                let [w, gap, h, er, ..] = a;
                if !sane(&[w, gap, h], er) {
                    return Real::NAN;
                }
                let grounded = matches!(self, Self::CpwgZ | Self::EpsEffCpwg);
                let (z, eps) = cpw(w, gap, h, er, t, grounded);
                if matches!(self, Self::CpwZ | Self::CpwgZ) {
                    z
                } else {
                    eps
                }
            }
            Self::CpwW | Self::CpwgW => {
                let [z0, gap, h, er, ..] = a;
                if !sane(&[gap, h], er) {
                    return Real::NAN;
                }
                let grounded = self == Self::CpwgW;
                width_for(z0, gap, |w| cpw(w, gap, h, er, t, grounded).0)
            }
            Self::StriplineZ => {
                let [w, b, er, ..] = a;
                if !sane(&[w, b], er) || t >= b {
                    return Real::NAN;
                }
                stripline(w, b, er, t)
            }
            Self::StriplineW => {
                let [z0, b, er, ..] = a;
                if !sane(&[b], er) || t >= b {
                    return Real::NAN;
                }
                width_for(z0, b, |w| stripline(w, b, er, t))
            }
            Self::StriplineOffsetZ => {
                let [w, h1, h2, er, ..] = a;
                if !sane(&[w, h1, h2], er) {
                    return Real::NAN;
                }
                stripline_offset(w, h1, h2, er, t)
            }
            Self::StriplineOffsetW => {
                let [z0, h1, h2, er, ..] = a;
                if !sane(&[h1, h2], er) {
                    return Real::NAN;
                }
                width_for(z0, h1.min(h2), |w| stripline_offset(w, h1, h2, er, t))
            }
            Self::CoupledMicrostripZOdd | Self::CoupledMicrostripZEven => {
                let [w, s, h, er, ..] = a;
                if !sane(&[w, s, h], er) {
                    return Real::NAN;
                }
                let (odd, even) = coupled_microstrip(w, s, h, er);
                if self == Self::CoupledMicrostripZOdd {
                    odd
                } else {
                    even
                }
            }
            Self::CoupledMicrostripW => {
                let [z_diff, s, h, er, ..] = a;
                if !sane(&[s, h], er) {
                    return Real::NAN;
                }
                width_for(z_diff, h, |w| 2.0 * coupled_microstrip(w, s, h, er).0)
            }
            Self::CoupledStriplineZOdd | Self::CoupledStriplineZEven => {
                let [w, s, b, er, ..] = a;
                if !sane(&[w, s, b], er) {
                    return Real::NAN;
                }
                let (odd, even) = coupled_stripline(w, s, b, er);
                if self == Self::CoupledStriplineZOdd {
                    odd
                } else {
                    even
                }
            }
            Self::CoupledStriplineW => {
                let [z_diff, s, b, er, ..] = a;
                if !sane(&[s, b], er) {
                    return Real::NAN;
                }
                width_for(z_diff, b, |w| 2.0 * coupled_stripline(w, s, b, er).0)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Real, b: Real, tolerance: Real) -> bool {
        (a - b).abs() <= tolerance * b.abs()
    }

    fn elliptic_k(k: Real) -> Real {
        elliptic_k_of((1.0 - k * k).sqrt())
    }

    #[test]
    fn the_elliptic_integral_matches_known_values() {
        assert!(close(elliptic_k(0.0), PI / 2.0, 1e-14));
        // K(1/√2) = Γ(1/4)² / (4√π).
        assert!(close(
            elliptic_k(0.5f64.sqrt()),
            1.854_074_677_301_372,
            1e-13
        ));
        assert!(close(k_ratio(0.5f64.sqrt()), 1.0, 1e-13));
    }

    #[test]
    fn a_microstrip_in_air_and_on_fr4_has_its_textbook_impedance() {
        let z = LineFunction::MicrostripZ;
        // w = h in air: 126.5 Ω.
        assert!(close(z.evaluate(&[1.0, 1.0, 1.0]), 126.5, 0.005));
        // 50 Ω on 1.6 mm of εr 4.5 is near 3 mm wide (KiCad's calculator:
        // 2.95 mm with 35 µm copper).
        let w = LineFunction::MicrostripW.evaluate(&[50.0, 1.6, 4.5, 0.035]);
        assert!((2.85..3.05).contains(&w), "{w}");
        assert!(close(z.evaluate(&[w, 1.6, 4.5, 0.035]), 50.0, 1e-9));
        // Copper narrows the line a 50 Ω impedance needs.
        assert!(LineFunction::MicrostripW.evaluate(&[50.0, 1.6, 4.5]) > w);
        let eps = LineFunction::EpsEffMicrostrip.evaluate(&[w, 1.6, 4.5]);
        assert!((3.3..3.6).contains(&eps), "{eps}");
    }

    #[test]
    fn a_stripline_by_wheeler_matches_cohns_exact_form_without_copper() {
        for (w, b, er) in [(0.5, 1.0, 1.0), (1.2, 1.6, 4.4), (0.2, 2.0, 3.0)] {
            let k = 1.0 / (PI * w / (2.0 * b)).cosh();
            let exact = 30.0 * PI / Real::sqrt(er) * k_ratio(k);
            let z = LineFunction::StriplineZ.evaluate(&[w, b, er]);
            assert!(close(z, exact, 0.01), "{z} against {exact}");
        }
        let w = LineFunction::StriplineW.evaluate(&[50.0, 1.0, 4.0, 0.035]);
        assert!(close(
            LineFunction::StriplineZ.evaluate(&[w, 1.0, 4.0, 0.035]),
            50.0,
            1e-9
        ));
        // Centered, the offset form is the centered one.
        let centered = LineFunction::StriplineZ.evaluate(&[0.4, 1.035, 4.0, 0.035]);
        let offset = LineFunction::StriplineOffsetZ.evaluate(&[0.4, 0.5, 0.5, 4.0, 0.035]);
        assert!(close(offset, centered, 1e-12));
    }

    #[test]
    fn coplanar_lines_tend_to_their_limits() {
        // On a thick substrate a CPW's permittivity is the mean of air's
        // and the substrate's, and a ground far below changes nothing.
        let eps = LineFunction::EpsEffCpw.evaluate(&[0.5, 0.2, 100.0, 9.0]);
        assert!(close(eps, 5.0, 1e-3), "{eps}");
        let cpw = LineFunction::CpwZ.evaluate(&[0.5, 0.2, 100.0, 9.0]);
        let cpwg = LineFunction::CpwgZ.evaluate(&[0.5, 0.2, 100.0, 9.0]);
        assert!(close(cpwg, cpw, 1e-3), "{cpwg} against {cpw}");
        // A ground near below pulls the impedance down.
        assert!(LineFunction::CpwgZ.evaluate(&[0.5, 0.2, 0.2, 9.0]) < cpw);
        for f in [LineFunction::CpwW, LineFunction::CpwgW] {
            let w = f.evaluate(&[50.0, 0.25, 1.6, 4.5, 0.035]);
            let z = if f == LineFunction::CpwW {
                LineFunction::CpwZ
            } else {
                LineFunction::CpwgZ
            };
            assert!(close(z.evaluate(&[w, 0.25, 1.6, 4.5, 0.035]), 50.0, 1e-9));
        }
    }

    #[test]
    fn coupled_lines_far_apart_are_single_lines() {
        let (w, b, er) = (0.4, 1.0, 4.0);
        let single = 30.0 * PI / Real::sqrt(er) * k_ratio(1.0 / (PI * w / (2.0 * b)).cosh());
        for f in [
            LineFunction::CoupledStriplineZOdd,
            LineFunction::CoupledStriplineZEven,
        ] {
            assert!(close(f.evaluate(&[w, 20.0, b, er]), single, 1e-6));
        }
        let (w, h, er) = (1.0, 0.8, 4.4);
        let single = LineFunction::MicrostripZ.evaluate(&[w, h, er]);
        for f in [
            LineFunction::CoupledMicrostripZOdd,
            LineFunction::CoupledMicrostripZEven,
        ] {
            let z = f.evaluate(&[w, 30.0, h, er]);
            assert!(close(z, single, 1e-6), "{z} against {single}");
        }
        // Close together, odd falls below even.
        let odd = LineFunction::CoupledMicrostripZOdd.evaluate(&[w, 0.2, h, er]);
        let even = LineFunction::CoupledMicrostripZEven.evaluate(&[w, 0.2, h, er]);
        assert!(odd < single && single < even, "{odd} {single} {even}");
        let w = LineFunction::CoupledMicrostripW.evaluate(&[100.0, 0.2, h, er]);
        assert!(close(
            2.0 * LineFunction::CoupledMicrostripZOdd.evaluate(&[w, 0.2, h, er]),
            100.0,
            1e-9
        ));
    }

    #[test]
    fn a_coupled_microstrip_matches_a_quasi_static_solve() {
        // A finite-difference Laplace solve, 0.02 mm cells, of 1 mm lines
        // on 0.8 mm of εr 4.4: single 62.9 Ω, and odd and even at gaps of
        // 0.2 and 1 mm. The single line by Hammerstad–Jensen is 63.5 Ω.
        for (s, odd, even) in [(0.2, 41.36, 79.15), (1.0, 55.88, 69.44)] {
            let args = [1.0, s, 0.8, 4.4];
            let z_odd = LineFunction::CoupledMicrostripZOdd.evaluate(&args);
            let z_even = LineFunction::CoupledMicrostripZEven.evaluate(&args);
            assert!(close(z_odd, odd, 0.05), "odd {z_odd} against {odd}");
            assert!(close(z_even, even, 0.05), "even {z_even} against {even}");
        }
    }

    #[test]
    fn sizes_out_of_range_give_no_value() {
        assert!(
            LineFunction::MicrostripZ
                .evaluate(&[-1.0, 1.0, 4.0])
                .is_nan()
        );
        assert!(
            LineFunction::MicrostripZ
                .evaluate(&[1.0, 1.0, 0.5])
                .is_nan()
        );
        assert!(
            LineFunction::MicrostripW
                .evaluate(&[1e6, 1.0, 4.0])
                .is_nan()
        );
        assert!(
            LineFunction::StriplineZ
                .evaluate(&[1.0, 1.0, 4.0, 2.0])
                .is_nan()
        );
    }
}
