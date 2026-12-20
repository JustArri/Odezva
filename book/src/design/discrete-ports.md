# Discrete ports

Status: implemented in the 1D FDTD (2026-12-15); since in the 2D and 3D FDTD and on the 3D GPU too (see each solver's [capabilities](../solvers/capabilities.md)).

A discrete port is a lumped element with a source: a resistor of the
port's impedance in series with a voltage source, at one place in the
domain. It excites the structure and receives from it, and S-parameters are
referred to its impedance, as in CST's discrete S-parameter port.

The ports on the domain's faces become **waveguide ports**, which is what
they are: they launch and receive the modes of the line beyond the face.
1D has only TEM modes.

## In the project

Both are excitations:

```
kind
├── waveguide_port { face, modes, reference_impedance? }
└── discrete_port  { position, modes, impedance? }
```

```json
{ "name": "feed", "signal": null,
  "kind": { "type": "discrete_port", "position": { "z": "40" },
            "modes": [{ "type": "tem", "polarization": { "angle": "0" } }],
            "impedance": "50" } }
```

- **`waveguide_port`** is the former `port`, unchanged otherwise. Files and
  requests with `"type": "port"` are still read; they are written back as
  `waveguide_port`. The format stays at version 1.
- **`position`**: constant lengths, `{ z }` in 1D, strictly inside the
  extent, as for [lumped elements](lumped-elements.md). Two discrete ports,
  or a port and an element, at the same place are an `overlap`.
- **`modes`**: as for waveguide ports, each a terminal with a polarization
  angle, at least one; two modes of one port must be perpendicular
  (`port_conflict`).
- **`impedance`**: Ω, constant and positive, 50 by default. S-parameters of
  the port are referred to it.
- In 2D a discrete port, as a voltage or current source, takes an
  optional `end` and spans an edge, with one mode along it
  ([2D](fdtd-2d-elements.md)).

## What it means in 1D

As for elements, a 1D discrete port is a **sheet across the domain** at z:
a sheet of resistance R per square in series with a source V_s(t) per
square. Its surface current along E is J = (E − V_s)/R.

- The sheet is the same for every polarization: a wave of any polarization
  sees R. Its source drives along the excited mode's polarization only.
- A sheet in an empty line sees the two half-lines in parallel, η₀/2, so
  a 50 Ω port there reflects S₁₁ = (η₀/2 − 50)/(η₀/2 + 50) ≈ 0.58, and an
  R = η₀/2 port is matched.

## Waves and S-parameters

With V = E at the sheet and I = −J the current the port drives into the
structure, the power waves referred to R are

- a = (V + R I)/(2√R) = V_s/(2√R), the incident wave;
- b = (V − R I)/(2√R) = (E − V_s/2)/√R, the outgoing one.

A port launches a = 1 √(W/m²) at the signal's peak, as a waveguide port
does: V_s = 2√R. Ports of both kinds mix in one S-matrix, each referred to
its own impedance.

## In the energy balance

A discrete port is a port: its row is ½|b|², the power it takes away, and
the power it brings is ½|a|². The resistance is part of the port, not an
element, so it is not counted as absorbed. Since V I = a² − b² at every
instant, the totals use ∫a² dt and ∫b² dt as for waveguide ports.

## In the 1D FDTD

- The port's z is a mesh breakpoint, and the port is solved with its node
  like a parallel resistor element, with the source as a current −V_s/R
  averaged over the step.
- The same limits as elements: not on a node of a time-varying,
  space-varying or dispersive material, not on a perfect conductor, not
  on another element's or port's node.
- Discrete ports need no capability of their own: solvers list
  `discrete_port` among their excitation types.

## In the GUI

- The excitation editor offers waveguide ports and discrete ports; a
  discrete port has a position and an impedance instead of a face and a
  reference impedance.
- The geometry strip draws a discrete port as a marker at its z.

## Checks

- A port in an empty line: S₁₁ = (η₀/2 − R)/(η₀/2 + R), 0 for R = η₀/2,
  when the available ½ W/m² leaves as ¼ W/m² each way.
- Two discrete ports apart in vacuum: S₁₁ and S₂₁ from the nodal
  equations of two shunt sheets joined by a line.
- A discrete port and a waveguide port: the mixed S-matrix is reciprocal,
  and its energy balance closes.

## Later

- Voltage and current sources without S-parameters: done as excitations
  of their own, see [Voltage and current sources](sources.md).
- Diodes are biased on the element instead of by a DC offset here: see
  [Diodes](diodes.md#bias).
