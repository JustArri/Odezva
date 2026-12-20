# Lumped elements

Status: implemented in the 1D FDTD (2026-12-15); since in the 2D and 3D FDTD and on the 3D GPU too (see each solver's [capabilities](../solvers/capabilities.md)).

A lumped element is a resistor, inductor and capacitor, in series or in
parallel, at one place in the domain: CST's "RLC" lumped element. Its
values are expressions and may vary in time, so a resistor can switch and
a capacitor can be a varactor, the parts of parametric circuits.

## In the project

Elements are a collection of their own, beside objects: they hold no
material and fill no volume.

```
Element { name, position, circuit }

position: Point                 { z } in 1D

circuit
└── rlc { topology: series | parallel, resistance?, inductance?, capacitance? }
```

```json
{ "name": "screen", "position": { "z": "37.5" },
  "circuit": { "type": "rlc", "topology": "parallel", "resistance": "376.73" } }
```

- **Values**: `resistance` in Ω, `inductance` and `capacitance` in the
  project's new inductance and capacitance units (nH and pF by default,
  as in CST). Each is optional, at least one is given, and every value is
  positive.
  - In **series**, an absent part is a short: Z = R + jωL + 1/(jωC).
  - In **parallel**, an absent part is open: Y = 1/R + 1/(jωL) + jωC.
- **Time**: values may use `$t`, nothing else. A time-varying value works
  in charge and flux, q = C(t)·V and Φ = L(t)·I, so the work the
  modulation does is counted, as for materials.
- **Position**: constant lengths, `{ z }` in 1D, strictly inside the
  domain's extent (not on its faces, where ports and plane waves enter).
  In 2D, `{ x, z }`, and an optional `end`: the element spans an edge
  along y, or one in the plane from position to end
  ([2D](fdtd-2d-elements.md)).

### What it means in 1D

A 1D field fills the whole x–y plane, so a 1D element is a **sheet across
the domain** at z. Its values are per square: a square of sheet of any
size between two edges has the impedance of the element. A sheet carries
a surface current J = Y·E (A/m) along E, so it acts on any polarization
alike.

That makes the classic thin screens exact test cases: a resistive sheet of
η₀ (376.73 Ω) a quarter wavelength in front of a conductor absorbs all of
a normal wave at that frequency (the Salisbury screen), and a sheet between
two ports transmits S₂₁ = 2 / (2 + η₀Y).

### Checks

| Issue | When |
|---|---|
| `invalid_setting` | A circuit without any value (as a 400 on edits) |
| `out_of_range` | A value that is not positive |
| `variable_not_allowed` | A value using `$x`, `$y` or `$z` |
| `dimension_mismatch` | `x` or `y` in a 1D position |
| `outside_domain` | A position not strictly inside the extent |
| `overlap` | Two elements at the same place |
| `unsupported` | A solver without the `lumped_elements` capability |

## Units

Projects gain two units, used only by elements so far:

| Unit | Choices | Default |
|---|---|---|
| `inductance` | H, mH, uH, nH, pH | nH |
| `capacitance` | F, mF, uF, nF, pF, fF | pF |

Files without them load with the defaults; the format stays at version 1.

## In the 1D FDTD

- **Mesh**: each element's z is a breakpoint, so a node sits on it.
- **Update**: the node's E and the element's own state advance together
  by the trapezoidal rule, which is second order and stable for any
  values: the node equation `ε d (E⁺ − E)/Δt = −ΔH − σ d Ē − J̄` with the
  element current J̄ averaged over the step, and the element's own
  relations, are linear in E⁺, so the node solves them exactly each step.
  - Parallel: J = E/R + I_L + d(C E)/dt, with Φ_L advanced by
    dΦ_L/dt = E and I_L = Φ_L / L(t).
  - Series: the branch current I and charge q obey
    E = R I + d(L I)/dt + q/C(t), dq/dt = I.
- **Limits**: an element may not sit on a node of a time-varying or
  dispersive material, nor in a perfect conductor; the run fails with a
  message saying so.
- **Energy**: the elements' stored energy (½CV² + ½LI²) counts in the
  energy decay and in the stored total.

## Results

The energy balance lists the elements beside the materials:

- `element_ids` and `elements`, `[elements, frequencies]`: the power each
  absorbs, ½ Re(E J*), negative where a time-varying element gives energy
  to the field.
- In the totals, the elements' losses add to `absorbed`, their stored
  energy to `stored`, and the work their modulation does to `modulation`.

Voltage and current outputs of elements come with voltage and current
monitors (see the [roadmap](roadmap.md)).

## In the GUI

- An **Elements** section after Geometry lists the elements, with an
  editor for name, position, topology and the three values.
- The geometry strip draws each element as a marker line at its z.
- The units editor has the inductance and capacitance units.
- The energy balance plots and lists the elements like the materials.

## Checks

The FDTD is tested against closed forms:

- A sheet between two ports: S₁₁ and S₂₁ of a parallel R, C, L and a
  series RLC, against S₂₁ = 2/(2 + η₀Y), S₁₁ = −η₀Y/(2 + η₀Y).
- A Salisbury screen: R = η₀ a quarter wavelength in front of an electric
  wall reflects nothing at that frequency, and |S₁₁| follows the
  transmission-line formula over the band.
- The energy balance of a resistive sheet: its absorbed power is
  1 − |S₁₁|² − |S₂₁|² of the incident, and the totals close.
- A capacitance C₀ + ΔC cos 2πf_m t: its first-order sidebands match a
  2 mm sheet of Δε = ΔC/(ε₀ · 2 mm), the material case already tested.
- A switched capacitance: the modulation total closes the balance.
