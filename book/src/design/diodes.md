# Diodes

Status: implemented in the 1D FDTD (2026-12-15); since in the 2D and 3D FDTD and on the 3D GPU too (see each solver's [capabilities](../solvers/capabilities.md)).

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
            breakdown_voltage?, breakdown_current?, temperature?,
            shunt_conductance?, parallel_capacitance?,
            bias?: { current } | { voltage } }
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
- Beyond SPICE, what CST's diode needs (see [CST's diode](#csts-diode)):
  a temperature T (K, 27 °C by default), a shunt conductance G<sub>S</sub>
  and a parallel capacitance C<sub>P</sub>. New quantities: temperature
  (K, fixed) and conductance, with a project unit.

## CST's diode

Status: implemented in the 1D FDTD (2026-12-15).

CST's lumped diode has five parameters: R in series with an ideal diode,
C across both, and the diode's characteristic I = I0 (e^(eU/kT) − 1) for
U ≥ 0 and I = Gs·U below, at temperature T. SPICE's model covers I0 (as
I<sub>S</sub>, with N = 1) and R (as R<sub>S</sub>); three fields add the
rest:

- **`temperature`** T sets the thermal voltage V<sub>t</sub> = kT/q. As
  in CST, I<sub>S</sub> and the other parameters are taken as given at
  T: no SPICE temperature scaling (XTI, EG). Kelvin only, since a °C unit
  would need an offset.
- **`shunt_conductance`** G<sub>S</sub> lies across the junction, inside
  R<sub>S</sub>, as CST's Gs acts on the diode's own voltage. Ours is
  linear at every voltage, so the current is smooth: it differs from
  CST's by I<sub>S</sub> in reverse and by G<sub>S</sub>·V forward, both
  negligible beside the exponential in practice.
- **`parallel_capacitance`** C<sub>P</sub> lies across the whole diode,
  R<sub>S</sub> included, as CST's C (and a package capacitance) does.

CST's diode is then: I<sub>S</sub> = I0, N = 1, R<sub>S</sub> = R,
G<sub>S</sub> = Gs, C<sub>P</sub> = C, T = T, with C<sub>J0</sub> and
τ<sub>T</sub> at 0. SPICE diodes keep their own parameters and may add
C<sub>P</sub> for a package.

## The model

For one diode, with V<sub>t</sub> = kT/q:

- Current: I<sub>d</sub> = I<sub>S</sub> (e^(V/N·V<sub>t</sub>) − 1) − I<sub>BR</sub> (e^(−(V+V<sub>BR</sub>)/N·V<sub>t</sub>) − e^(−V<sub>BR</sub>/N·V<sub>t</sub>)),
  the second term only with V<sub>BR</sub>. SPICE's breakdown is piecewise; this sum is
  smooth, 0 at rest, and gives I<sub>BR</sub> at −V<sub>BR</sub>.
- With G<sub>S</sub>, the junction current adds G<sub>S</sub>·V.
- Charge: SPICE's depletion charge, C<sub>J0</sub>·V<sub>J</sub>/(1−M)·(1 − (1 − V/V<sub>J</sub>)^(1−M))
  below F<sub>C</sub>·V<sub>J</sub> and its linear-capacitance continuation above, plus τ<sub>T</sub> times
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

A 1D run holds E along one axis, or two at right angles. A diode along an
axis is exact on it and carries no current on the other; one at another
angle would couple the two, so the run fails and says so.

## In the 1D FDTD

Per step, with the junction voltage V<sub>j</sub> as the unknown:

- Ī = (I<sub>d</sub> + I<sub>d</sub>⁺)/2 + (q⁺ − q)/Δt, the diode's current over the step;
- V̄ = V̄<sub>j</sub> + R̄<sub>S</sub>·Ī, with V̄ = s·p·Ē;
- E⁺ = E<sub>free</sub> − cb·s·Ī/p, the node's update.

Together, g(V<sub>j</sub>⁺) = s·p·(E + E<sub>free</sub>)/2 − (V<sub>j</sub> + V<sub>j</sub>⁺)/2 − (cb/2 + R̄<sub>S</sub>)·Ī = 0.
g is strictly decreasing, so it has one root: the step widens a bracket
from the last V<sub>j</sub>, then iterates Newton, falling back to bisection when a
step leaves the bracket. That replaces SPICE's voltage limiting and always
converges.

C<sub>P</sub> sees the sheet's E·p and carries its J·p, so per square it
is a capacitance C<sub>P</sub> across the node, stepped in charge:
J̄<sub>P</sub> = (C<sub>P</sub>⁺E⁺ − C<sub>P</sub>E)/Δt. Folded into the
node's update, E⁺ = E′<sub>free</sub> − cb′·s·Ī/p with
m = 1 + cb·C<sub>P</sub>⁺/Δt, E′<sub>free</sub> = (E<sub>free</sub> +
cb·C<sub>P</sub>·E/Δt)/m and cb′ = cb/m, so the diode's equation keeps its
one unknown. C<sub>P</sub> stores ½C<sub>P</sub>E² per square.

The books, per step and per square: delivered Δt·Ē·J̄; dissipated
Δt·(V̄<sub>j</sub>·Ī<sub>d</sub> + R̄<sub>S</sub>·Ī²)/p²; stored U(V<sub>j</sub>)/p². What is left is the modulation
of time-varying parameters, plus a residue of the scheme's order.

## Bias

Status: implemented in the 1D FDTD (2026-12-15).

A diode can sit at an operating point other than rest, as detectors
(a forward current) and varactors (a reverse voltage) do:

- `bias: { "current": "2e-5" }`: the DC current through the diode, A;
- `bias: { "voltage": "-3" }`: the DC voltage across it, R<sub>S</sub> included, V.

Both are forward positive and constant. The bias acts as an ideal bias
tee: it holds the operating point, and the bias network stays out of the
field model.

### Why on the diode

Field solvers have no bias setting of their own. Circuit simulators find
the DC operating point first, then solve the signal around it; EM tools
that hand diodes to a circuit simulator inherit that. Time-domain tools
that keep the diode in the field (CST's lumped elements, XFdtd) bias it
with ideal DC sources excited together with the RF port. That run holds
the total field: its S-parameters mix the bias transient into the
response, and CST filters out the DC by default to keep them usable.

A bias on the diode takes the circuit simulators' route, locally. It needs
no DC run before the signal, works with open faces (in 1D a DC field
would leak out of them), lets each diode have its own operating point,
and keeps S-parameters, spectra, energy decay and the books those of the
signal alone. A discrete port with a DC offset was tried first and
dropped for these reasons. [Ideal sources](sources.md) and
[solving excitations together](simultaneous.md) exist now, for modeling a
bias network in the field.

### How runs use it

- The operating point V₀ is the junction voltage at which the bias holds:
  I<sub>d</sub>(V₀) = I for a current, V₀ + R<sub>S</sub>·I<sub>d</sub>(V₀) = V for a voltage. Both grow
  with V₀, so bisection over a widened bracket finds it. A current below
  −I<sub>S</sub> has no V₀ without breakdown, and the run fails and says so.
- The run's fields are the deviations from the operating point. Each step
  uses the diode shifted to V₀: I<sub>d</sub>(V₀ + v) − I<sub>d</sub>(V₀), q(V₀ + v) − q(V₀),
  and a stored energy U(V₀ + v) − U(V₀) − V₀·Δq, so nothing flows, and
  nothing is stored, at rest.
- The parameters of a biased diode must be constant, since the operating
  point would move with them.
- The DC that a strong signal rectifies settles through the structure.
  That is right for a current bias, where it is the detector's video
  voltage. A voltage bias would clamp it; an ideal choke in the run would
  model that, if someone needs it.

## Checks

- At rest, with a tiny pitch: S-parameters of R<sub>S</sub> in series with
  g₀ = I<sub>S</sub>/(N·V<sub>t</sub>) ∥ (C<sub>J0</sub> + τ<sub>T</sub>·g₀), between two ports.
- Driven by a strong plane wave into breakdown and forward bias: the
  transmitted field against the diode's circuit equation behind η₀/2,
  integrated apart with RK4.
- The energy totals close with no modulation from a constant diode.
- A diode across the polarization is not there; at 30° the run fails.
- Biased to −3 V, 20 µA, 200 µA and −1 µA (in breakdown), between two
  ports: S-parameters of the small-signal circuit at the operating point
  within 0.005.
- A biased diode's books close with no modulation; one with a varying
  parameter fails the run.
- The operating point holds its current or voltage.
- The model's current, charge and energy are consistent derivatives.
- CST's diode (R, G<sub>S</sub>, C<sub>P</sub>, 350 K, no junction
  charge) driven into blocking and conduction: the transmitted field
  against its circuit equation, integrated apart with RK4, within 2 % of
  the peak.
- At rest with T, G<sub>S</sub> and C<sub>P</sub>: S-parameters of
  C<sub>P</sub> ∥ (R<sub>S</sub> + junction) within 0.01.
- The books close with T, G<sub>S</sub> and C<sub>P</sub>; a modulated
  C<sub>P</sub> gives energy and they still close.
- The temperature sets the thermal voltage, and a shunt lets a bias draw
  any reverse current.

## Later

- An ideal choke for voltage biases, if rectified DC must be clamped.
- Absolute spectra of port waves, since S-parameters of a nonlinear run
  depend on the drive.
- SPICE's temperature scaling (XTI, EG, TNOM) and level-3 parameters
  (IKF, …) if users ask.
- The same model as a device of the circuit solver.
