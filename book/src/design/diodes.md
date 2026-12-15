# Diodes

Status: implemented in the 1D FDTD (2026-12-15).

A diode element, as MWS and SPICE have it: a fixed device model whose
parameters are ordinary fields, not values that depend on the element's
voltage. The expression engine does not change; the model is native code.

## In the project

A third circuit beside `rlc`:

```
circuit
└── diode { angle, pitch, saturation_current?, emission_coefficient?,
            series_resistance?, junction_capacitance?, junction_potential?,
            grading_coefficient?, depletion_coefficient?, transit_time?,
            breakdown_voltage?, breakdown_current? }
```

- The parameters are SPICE level-1's (IS, N, RS, CJO, VJ, M, FC, TT, BV,
  IBV) under descriptive names, with SPICE's defaults when absent. They
  are constant or vary with `$t`, like RLC values.
- `angle` (constant): the direction of forward current. A diode is
  directional, unlike R, L and C.
- `pitch` (constant length): in 1D, the period of the array of diodes the
  sheet is.
- New quantities: voltage (V) and current (A). M and FC take a new range,
  from 0 up to, not including, 1.
- A capability `diodes` beside `lumped_elements`, so a solver can take RLC
  elements and refuse diodes.
- The temperature is fixed at 27 °C (SPICE's TNOM). A temperature field
  can come later.

## The model

For one diode, with Vt = kT/q:

- Current: Id = IS (e^(V/N·Vt) − 1) − IBV (e^(−(V+BV)/N·Vt) − e^(−BV/N·Vt)),
  the second term only with BV. SPICE's breakdown is piecewise; this sum is
  smooth, 0 at rest, and gives IBV at −BV.
- Charge: SPICE's depletion charge, CJO·VJ/(1−M)·(1 − (1 − V/VJ)^(1−M))
  below FC·VJ and its linear-capacitance continuation above, plus TT times
  the forward current (not the breakdown current).
- Stored energy: U(V) = ∫₀ⱽ v dq, in closed form for both charges, so the
  books can separate what the junction stores from what it dissipates and
  from what a time-varying parameter gives.
- The exponentials continue linearly beyond e⁸⁰, so no iterate overflows.

## In 1D

A sheet is a square array of diodes of period p: one diode per p², each
across a gap p along its direction. With s = ±1 the sign of the diode's
direction along the run's polarization, a diode sees V = s·E·p and the
sheet carries J = s·I/p. Its small-signal admittance per square is then the
diode's own, independent of p; p sets the field at which it turns
nonlinear.

A 1D run holds one polarization. A diode along it is exact, one across it
carries no current, and one at another angle would need the other
polarization, so the run fails and says so.

## In the 1D FDTD

Per step, with the junction voltage Vj as the unknown:

- Ī = (Id + Id⁺)/2 + (q⁺ − q)/Δt, the diode's current over the step;
- V̄ = V̄j + R̄s·Ī, with V̄ = s·p·Ē;
- E⁺ = E_free − cb·s·Ī/p, the node's update.

Together, g(Vj⁺) = s·p·(E + E_free)/2 − (Vj + Vj⁺)/2 − (cb/2 + R̄s)·Ī = 0.
g is strictly decreasing, so it has one root: the step widens a bracket
from the last Vj, then iterates Newton, falling back to bisection when a
step leaves the bracket. That replaces SPICE's voltage limiting and always
converges.

The books, per step and per square: delivered Δt·Ē·J̄; dissipated
Δt·(V̄j·Īd + R̄s·Ī²)/p²; stored U(Vj)/p². What is left is the modulation
of time-varying parameters, plus a residue of the scheme's order.

## Checks

- At rest, with a tiny pitch: S-parameters of RS in series with
  g₀ = IS/(N·Vt) ∥ (CJO + TT·g₀), between two ports.
- Driven by a strong plane wave into breakdown and forward bias: the
  transmitted field against the diode's circuit equation behind η₀/2,
  integrated apart with RK4.
- The energy totals close with no modulation from a constant diode.
- A diode across the polarization is not there; at 30° the run fails.
- The model's current, charge and energy are consistent derivatives.

## Later

- A DC offset in signals, to bias diodes from a discrete port.
- Absolute spectra of port waves, since S-parameters of a nonlinear run
  depend on the drive.
- Temperature; SPICE level-3 parameters (IKF, …) if users ask.
- The same model as a device of the circuit solver.
