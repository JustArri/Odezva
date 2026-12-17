//! The general update of one point whose material varies, is dispersive or
//! is nonlinear: a 1D node or cell, a 2D field component's point.
//!
//! It advances the flux (D at nodes, B at cells) and recovers the field
//! from it, so D and B stay continuous when a material changes in time:
//!
//! ```text
//! D* = D + dt curl H
//! E⁺ (ε₀ε_r + Σβ + dt σ/2) = D* − dt σ/2 E − Σ_Debye (α P + β E) − Σ_other P⁺
//! D⁺ = D* − dt σ/2 (E⁺ + E)
//! ```
//!
//! Debye terms use the trapezoid rule (`P⁺ = α P + β (E⁺ + E)`), Lorentz
//! and Drude terms the central difference with the old field. The magnetic
//! side is the same with B, H, μ and magnetization.
//!
//! A term whose values vary takes new coefficients with the conductivity,
//! half a step from the field: its polarization and that polarization's
//! rate of change carry over, so it follows its equation of motion with the
//! values of the moment.

use crate::{
    expressions::runtime::ExpressionRuntime,
    jobs::results::Complex,
    medium::{EPS_0, MU_0, Materials, Property, Term},
};

/// A value may fall to this fraction of its sampled minimum before the time
/// step is unstable for it (0.95², from the Courant factor).
pub const STABLE_FRACTION: f64 = 0.9025;

struct Debye {
    term: Term<Property>,
    /// The share of the point the term's material fills.
    weight: f64,
    alpha: f64,
    beta: f64,
    p: f64,
}

/// A Lorentz or Drude term: `P⁺ = a P + b P⁻ + c F`.
struct Oscillator {
    term: Term<Property>,
    weight: f64,
    a: f64,
    b: f64,
    c: f64,
    p: f64,
    previous: f64,
}

/// A pole pair: `P⁺ = α P + β (F⁺ + F)` for the pole with Im > 0, the
/// pair's polarization 2 Re P.
struct Pair {
    term: Term<Property>,
    weight: f64,
    alpha: Complex,
    beta: Complex,
    p: Complex,
}

pub struct Point {
    /// The point's index in the solver's array.
    pub index: usize,
    /// `(material, weight)` of what makes up the point, weights summing to 1.
    pub sides: Vec<(usize, f64)>,
    /// The point's coordinate in the runtime.
    pub coordinate: usize,
    /// The smallest relative permittivity (or permeability) the time step
    /// allows.
    pub min_relative: f64,
    /// ε₀ or μ₀.
    pub vacuum: f64,
    pub relative: f64,
    /// The relative value before the last evaluation.
    pub previous: f64,
    conductivity: f64,
    flux: f64,
    /// The new field, until it is stored.
    pub next: f64,
    debye: Vec<Debye>,
    oscillators: Vec<Oscillator>,
    pairs: Vec<Pair>,
    /// Whether a term's values vary.
    varying_terms: bool,
    /// χ⁽²⁾ and χ⁽³⁾ of an electric point, weighted by its sides.
    pub nonlinear: (f64, f64),
    /// The square of the E perpendicular to it in a 2D plane (V/m)², for
    /// χ⁽³⁾'s |E|²; 0 in 1D and along y.
    pub transverse: f64,
}

/// A dispersion term's coefficients as the step takes them, for a solver
/// that steps points elsewhere (a GPU).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Coefficients {
    /// `P⁺ = α P + β (F⁺ + F)`.
    Debye { alpha: f64, beta: f64 },
    /// `P⁺ = a P + b P⁻ + c F`.
    Oscillator { a: f64, b: f64, c: f64 },
    /// A pole pair, `P⁺ = α P + β (F⁺ + F)` in complex numbers, the
    /// polarization 2 Re P.
    Pair { alpha: Complex, beta: Complex },
}

/// Which property a point takes from its materials.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantity {
    /// ε_r or μ_r.
    Relative,
    /// σ or σ_m, with the terms that vary.
    Conductivity,
}

impl Point {
    /// The conductivity now: S/m at a node, Ω/m at a cell.
    pub fn conductivity(&self) -> f64 {
        self.conductivity
    }

    /// Its terms' coefficients: Debye terms, then pole pairs, then Lorentz
    /// and Drude terms.
    pub fn coefficients(&self) -> Vec<Coefficients> {
        let debye = self.debye.iter().map(|term| Coefficients::Debye {
            alpha: term.alpha,
            beta: term.beta,
        });
        let pairs = self.pairs.iter().map(|term| Coefficients::Pair {
            alpha: term.alpha,
            beta: term.beta,
        });
        let oscillators = self
            .oscillators
            .iter()
            .map(|term| Coefficients::Oscillator {
                a: term.a,
                b: term.b,
                c: term.c,
            });
        debye.chain(pairs).chain(oscillators).collect()
    }

    /// D at a node, B at a cell, at the field's time.
    pub fn flux(&self) -> f64 {
        self.flux
    }

    /// The polarization of its dispersion terms, C/m² at a node (P), T at a
    /// cell (μ₀M), at the field's time.
    pub fn polarization(&self) -> f64 {
        self.debye.iter().map(|term| term.p).sum::<f64>()
            + self.oscillators.iter().map(|term| term.p).sum::<f64>()
            + self.pairs.iter().map(|term| 2.0 * term.p.re).sum::<f64>()
    }

    /// A point of `sides`, electric (ε, σ, D) or magnetic (μ, σ_m, B),
    /// stepped with `dt`; its values come with [`Self::evaluate`].
    pub fn new(
        index: usize,
        sides: Vec<(usize, f64)>,
        coordinate: usize,
        min_relative: f64,
        electric: bool,
        materials: &Materials,
        dt: f64,
    ) -> Self {
        let vacuum = if electric { EPS_0 } else { MU_0 };
        let mut debye = Vec::new();
        let mut oscillators = Vec::new();
        let mut pairs = Vec::new();
        for &(material, weight) in &sides {
            let material = &materials.list[material];
            let terms = if electric {
                &material.electric
            } else {
                &material.magnetic
            };
            for &term in terms {
                match term {
                    Term::Debye { .. } => debye.push(Debye {
                        term,
                        weight,
                        alpha: 0.0,
                        beta: 0.0,
                        p: 0.0,
                    }),
                    Term::Lorentz { .. } | Term::Drude { .. } => oscillators.push(Oscillator {
                        term,
                        weight,
                        a: 0.0,
                        b: 0.0,
                        c: 0.0,
                        p: 0.0,
                        previous: 0.0,
                    }),
                    Term::Pole { .. } => pairs.push(Pair {
                        term,
                        weight,
                        alpha: Complex::default(),
                        beta: Complex::default(),
                        p: Complex::default(),
                    }),
                }
            }
        }
        // Constant terms once; varying ones when evaluated.
        for term in &mut debye {
            if !term.term.is_varying() {
                term.set(term.term.at(None, 0), vacuum, dt);
            }
        }
        for term in &mut oscillators {
            if !term.term.is_varying() {
                term.set(term.term.at(None, 0), vacuum, dt);
            }
        }
        for term in &mut pairs {
            if !term.term.is_varying() {
                term.set(term.term.at(None, 0), vacuum, dt);
            }
        }
        let varying_terms = debye.iter().any(|term| term.term.is_varying())
            || oscillators.iter().any(|term| term.term.is_varying())
            || pairs.iter().any(|term| term.term.is_varying());
        let nonlinear = if electric {
            sides
                .iter()
                .fold((0.0, 0.0), |(chi2, chi3), &(material, weight)| {
                    let (two, three) = materials.list[material].nonlinear;
                    (chi2 + weight * two, chi3 + weight * three)
                })
        } else {
            (0.0, 0.0)
        };
        Self {
            index,
            sides,
            coordinate,
            min_relative,
            vacuum,
            relative: 1.0,
            previous: 1.0,
            conductivity: 0.0,
            flux: 0.0,
            next: 0.0,
            debye,
            oscillators,
            pairs,
            varying_terms,
            nonlinear,
            transverse: 0.0,
        }
    }

    /// The energy its nonlinear polarization holds at `field`, J/m³:
    /// ∫E d(ε₀χ⁽²⁾E² + ε₀χ⁽³⁾|E|²E), its component's share of the χ⁽³⁾
    /// part, so the shares of a 2D plane's two components add up to
    /// ¾ε₀χ⁽³⁾|E|⁴.
    pub fn nonlinear_energy(&self, field: f64) -> f64 {
        let (chi2, chi3) = self.nonlinear;
        let squared = field * field;
        self.vacuum
            * (2.0 / 3.0 * chi2 * squared * field
                + 0.75 * chi3 * (squared + self.transverse) * squared)
    }

    /// Whether it is electric.
    pub fn electric(&self) -> bool {
        self.vacuum == EPS_0
    }

    /// Whether `quantity` can change in time: a side varies in time and
    /// its ε_r (μ_r) does, or its conductivity or a term's values.
    pub fn varies(&self, materials: &Materials, quantity: Quantity) -> bool {
        let electric = self.electric();
        self.sides.iter().any(|&(material, _)| {
            let material = &materials.list[material];
            let terms = if electric {
                &material.electric
            } else {
                &material.magnetic
            };
            material.time_varying
                && match (quantity, electric) {
                    (Quantity::Relative, true) => material.eps_r.is_varying(),
                    (Quantity::Relative, false) => material.mu_r.is_varying(),
                    (Quantity::Conductivity, true) => {
                        material.sigma.is_varying() || terms.iter().any(Term::is_varying)
                    }
                    (Quantity::Conductivity, false) => {
                        material.sigma_m.is_varying() || terms.iter().any(Term::is_varying)
                    }
                }
        })
    }

    /// Takes `quantity` from its sides at the runtime's last evaluation
    /// (`time`, s, for messages), checking it stays where the time step
    /// holds; `place` says where the point is.
    pub fn evaluate(
        &mut self,
        materials: &Materials,
        runtime: Option<&ExpressionRuntime>,
        quantity: Quantity,
        dt: f64,
        place: impl Fn() -> String,
    ) -> Result<(), String> {
        let electric = self.electric();
        let value: f64 = self
            .sides
            .iter()
            .map(|&(material, weight)| {
                let material = &materials.list[material];
                let property = match (quantity, electric) {
                    (Quantity::Relative, true) => &material.eps_r,
                    (Quantity::Relative, false) => &material.mu_r,
                    (Quantity::Conductivity, true) => &material.sigma,
                    (Quantity::Conductivity, false) => &material.sigma_m,
                };
                weight * property.value(runtime, self.coordinate)
            })
            .sum();
        match quantity {
            Quantity::Relative => {
                if value.is_nan() || value < STABLE_FRACTION * self.min_relative {
                    let name = if electric {
                        "permittivity"
                    } else {
                        "permeability"
                    };
                    return Err(format!(
                        "the relative {name} fell to {value} {}, below the lowest value \
                         sampled before the run ({}); the time step is not stable for it",
                        place(),
                        self.min_relative
                    ));
                }
                self.previous = self.relative;
                self.relative = value;
            }
            Quantity::Conductivity => {
                if value.is_nan() || value < 0.0 {
                    return Err(format!("a conductivity is {value} {}", place()));
                }
                self.conductivity = value;
                if self.varying_terms {
                    self.set_terms(runtime, dt)
                        .map_err(|error| format!("{error} {}", place()))?;
                }
            }
        }
        Ok(())
    }

    /// New coefficients for the varying terms, from `runtime`.
    fn set_terms(&mut self, runtime: Option<&ExpressionRuntime>, dt: f64) -> Result<(), String> {
        let (point, vacuum) = (self.coordinate, self.vacuum);
        let values = |term: &Term<Property>| {
            let values = term.at(runtime, point);
            match values.invalid() {
                Some(why) => Err(format!("a dispersion term has {why}")),
                None => Ok(values),
            }
        };
        for term in self.debye.iter_mut().filter(|term| term.term.is_varying()) {
            term.set(values(&term.term)?, vacuum, dt);
        }
        for term in self
            .oscillators
            .iter_mut()
            .filter(|term| term.term.is_varying())
        {
            term.set(values(&term.term)?, vacuum, dt);
        }
        for term in self.pairs.iter_mut().filter(|term| term.term.is_varying()) {
            term.set(values(&term.term)?, vacuum, dt);
        }
        Ok(())
    }

    /// Advances the point: `delta` is dt times the curl (with its sign),
    /// `old` the field before. Returns the new field; fails when a
    /// nonlinear point's incremental permittivity leaves the stable range.
    pub fn step(&mut self, old: f64, delta: f64, dt: f64) -> Result<f64, String> {
        let flux = self.flux + delta;
        let half_loss = dt * self.conductivity / 2.0;
        let mut numerator = flux - half_loss * old;
        let mut denominator = self.vacuum * self.relative + half_loss;
        for term in &self.debye {
            numerator -= term.alpha * term.p + term.beta * old;
            denominator += term.beta;
        }
        for term in &self.pairs {
            numerator -= 2.0 * (term.alpha * term.p + term.beta * old).re;
            denominator += 2.0 * term.beta.re;
        }
        for term in &mut self.oscillators {
            let next = term.a * term.p + term.b * term.previous + term.c * old;
            term.previous = term.p;
            term.p = next;
            numerator -= next;
        }
        let new = if self.nonlinear == (0.0, 0.0) {
            numerator / denominator
        } else {
            self.solve_nonlinear(numerator, denominator)?
        };
        self.flux = flux - half_loss * (new + old);
        for term in &mut self.debye {
            term.p = term.alpha * term.p + term.beta * (new + old);
        }
        for term in &mut self.pairs {
            term.p = term.alpha * term.p + term.beta * (new + old);
        }
        Ok(new)
    }

    /// E with `denominator` E + ε₀(χ⁽²⁾E² + χ⁽³⁾(E² + E⊥²)E) = `numerator`,
    /// E⊥ being [`Self::transverse`], by Newton's method from the linear
    /// solution.
    fn solve_nonlinear(&self, numerator: f64, denominator: f64) -> Result<f64, String> {
        let (chi2, chi3) = (
            self.vacuum * self.nonlinear.0,
            self.vacuum * self.nonlinear.1,
        );
        let transverse = self.transverse;
        let slope = |e: f64| denominator + 2.0 * chi2 * e + chi3 * (3.0 * e * e + transverse);
        let mut e = numerator / denominator;
        for _ in 0..NEWTON_STEPS {
            let residual =
                denominator * e + chi2 * e * e + chi3 * (e * e + transverse) * e - numerator;
            let step = residual / slope(e);
            e -= step;
            if step.abs() <= 1e-12 * e.abs().max(f64::MIN_POSITIVE) {
                break;
            }
        }
        // The incremental permittivity dD/dE sets the time step's limit.
        let relative = (slope(e) - (denominator - self.vacuum * self.relative)) / self.vacuum;
        let lowest = STABLE_FRACTION * self.min_relative;
        if relative.is_nan() || relative < lowest || !e.is_finite() {
            return Err(format!(
                "the field {e:.4e} V/m drove a nonlinear material's incremental relative \
                 permittivity to {relative:.4}, below the lowest the time step allows \
                 ({lowest:.4}); lower the excitation or the susceptibilities"
            ));
        }
        Ok(e)
    }
}

/// Newton iterations for a nonlinear point's field.
const NEWTON_STEPS: usize = 30;

impl Debye {
    /// The coefficients for `values`, a Debye term's.
    fn set(&mut self, values: Term, vacuum: f64, dt: f64) {
        let Term::Debye { delta, tau } = values else {
            return;
        };
        self.alpha = (2.0 * tau - dt) / (2.0 * tau + dt);
        self.beta = vacuum * delta * self.weight * dt / (2.0 * tau + dt);
    }
}

impl Pair {
    /// The coefficients for `values`, a pole's: of P' = p P + vacuum r F,
    /// by the trapezoidal rule.
    fn set(&mut self, values: Term, vacuum: f64, dt: f64) {
        let Term::Pole { pole, residue } = values else {
            return;
        };
        let p = Complex::new(pole.0, pole.1);
        let r = Complex::new(residue.0, residue.1);
        let one = Complex::new(1.0, 0.0);
        let denominator = one - p * (dt / 2.0);
        self.alpha = (one + p * (dt / 2.0)) / denominator;
        self.beta = r * (vacuum * self.weight * dt / 2.0) / denominator;
    }
}

impl Oscillator {
    /// The coefficients for `values`, a Lorentz or Drude term's: of
    /// `P'' + γ P' + ω₀² P = source F`.
    fn set(&mut self, values: Term, vacuum: f64, dt: f64) {
        let (omega, gamma, source) = match values {
            Term::Lorentz {
                delta,
                omega,
                gamma,
            } => (omega, gamma, vacuum * self.weight * delta * omega * omega),
            Term::Drude { omega, gamma } => (0.0, gamma, vacuum * self.weight * omega * omega),
            Term::Debye { .. } | Term::Pole { .. } => return,
        };
        let c1 = 1.0 / (dt * dt) + gamma / (2.0 * dt);
        self.a = (2.0 / (dt * dt) - omega * omega) / c1;
        self.b = -(1.0 / (dt * dt) - gamma / (2.0 * dt)) / c1;
        self.c = source / c1;
    }
}
