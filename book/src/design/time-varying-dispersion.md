# Time-varying dispersion

Debye, Lorentz and Drude terms may vary in time and space, as ε_r, μ_r
and the conductivities already may. A plasma that is switched on, a
resonance tuned by a bias, a relaxation time graded through a layer: each
is a term whose fields use `$t` or `$z`.

## What other tools do

- **CST** has no time-varying electromagnetic materials; dispersion
  parameters are constants.
- **Lumerical** reaches them through custom material plugins written in
  C++; **Meep** and **openEMS** have no built-in time dependence for
  susceptibilities.
- The literature on time-varying media (flash ionization, temporal
  boundaries in dispersive media) models them with the term's equation of
  motion and time-dependent coefficients, which is what we run.

## The model

Each term is its equation of motion with the values of the moment:

| Term | Equation |
|---|---|
| Debye | τ(t) dP/dt + P = ε₀ Δ(t) E |
| Lorentz | d²P/dt² + γ(t) dP/dt + ω₀(t)² P = ε₀ Δ(t) ω₀(t)² E |
| Drude | d²P/dt² + ν(t) dP/dt = ε₀ ω_p(t)² E |

The polarization and its rate of change (the current, for a plasma) are
continuous across a change. For a plasma this means new electrons are
born at rest, so a plasma switched on around a wave keeps the wave's
wavelength and raises its frequency to √(f² + f_p²).

The frequency-domain χ(f) of a varying term holds only while it changes
slowly against its own time scales. The material's response plot warns
that a varying term has no single response.

## In the solver

- A varying term takes new coefficients with the conductivity, half a
  step from the field, which centers the Debye trapezoid rule. Its
  polarization history carries over.
- Before the run, each material is sampled over space and the expected
  run time, as ε_r is. The samples check the values and bound the time
  step by the highest natural frequency and the mesh by the largest
  index. A value the samples did not see that is out of range stops the
  run with its place and time.
- The energy a changing term exchanges with the wave counts as the
  material's absorbed power, which can be negative. The `modulation`
  total holds only the changes of ε_r and μ_r.

The mesh's index weights each frequency by f / f_max, so the shortest
wavelength c / (f |n|) in the band sets the cells. Without the weight, a
plasma's large |n| far below its plasma frequency would mesh it many
times finer than its fields vary.

## Where we differ

- **Built in, as expressions.** No plugin and no scripting: a term field
  is an expression like any other.
- **Space too.** The same mechanism gives graded terms at no cost.

## Tests

- Flash ionization: a plasma of 8 GHz switched on at 4 ns around a 6 GHz
  pulse sends it on at 10 GHz, within 2 %.
- A term whose fields use `$t` but keep their values runs exactly as the
  constant term, for Debye, Lorentz and Drude terms.
- A plasma switched on while a pulse is inside keeps part of its energy as
  the plasma's absorbed energy, and the time-domain totals add up to 2 %.
