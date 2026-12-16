# 2D FDTD elements, discrete ports and sources

Status: decided and built on 2026-12-16 (autonomously, at the user's
request); phase 5 of the [2D FDTD](fdtd-2d.md), as its
[proposal](fdtd-2d.md#elements-discrete-ports-and-point-sources) had it.

## In the project

Elements, discrete ports, voltage sources and current sources gain an
optional `end`, a point, beside their `position`:

```json
{ "name": "load", "position": { "x": "0", "z": "30" }, "end": { "x": "10", "z": "30" },
  "circuit": { "type": "rlc", "topology": "parallel", "resistance": "2" } }
```

- **Without an end** a 2D element spans an **edge along y** through its
  position: one Eᵧ, TE_y. It is a line along y. Its RLC values or
  admittance hold for a 1 m length of it. A diode, a circuit or a source is
  an array of its `pitch` in series along y, each across a gap of the
  pitch.
- **With an end** it spans the grid's **edges from position to end**, along
  x or z: a chain of Eₓ or E_z, TM_y, its voltage ∫E·dl. It is a strip
  along y. Its RLC values or admittance hold for 1 m of strip. A diode, a
  circuit or a source is an array of its pitch side by side along y.
- **Direction**: a diode's, a circuit's or a source's `angle`, and a
  discrete port's mode polarization, is 0° from position to end (or along
  +y without an end) or 180° the other way. Any other angle is a
  `dimension_mismatch`. A discrete port has one mode in 2D.
- **Checks**: an end not along x or z, or at the position, is
  `invalid_shape`. An end may lie on the extent's faces, as an edge across
  a parallel-plate line ends on its plates, but the edge may not run along
  a face. 1D projects refuse an end (`dimension_mismatch`, as a 400 on
  edits). Two at the same position and end are an `overlap`.
- Current densities and field sources stay 1D only.

The scale makes 2D's per-unit-length quantities natural: a 2 Ω resistor
across a parallel-plate line 10 mm high loads a line whose impedance is
η₀ · 10 mm per metre along y, 3.77 Ω, as a 2 Ω shunt on 1 m of it.

## In the solver

The 1D solver's elements (RLC, diodes, Touchstone blocks, circuits,
discrete ports and ideal sources) moved unchanged into `odezva-fdtd`.
They step one sheet's E against its current J, E⁺ = free − cb J, and the
1D grid hands each its node. The 2D grid maps an edge onto that sheet:

- the sheet's E is V/s, s being the pitch of a diode, circuit or source
  and 1 m for the rest, and its J is the current per metre in the plane
  or the line current over s along y, so the engine's per-square values
  and its pitch mean what the project says;
- each component carries the current density hᵢ J: ±1 over its dual
  cell's width across the edge in the plane, or s over its dual area
  along y;
- with each component's weight gᵢ in the sheet's E (±Δᵢ/s along the
  chain, 1 along y), the sheet's free E is Σ gᵢ freeᵢ and its cb is
  Σ gᵢ bᵢ hᵢ, b being the component's own update coefficient. After the
  engine steps the sheet, each component takes its share of the current.

The mesher puts lines through every position and end. An edge may not
reach into a perfect conductor or onto an electric wall, nor share a
point with the general update or another edge. A sheet's energy and
power are its engine's times s, per metre along y, in the energy balance
and its books. Discrete ports are exits of their own, their waves
(V − V_s/2)/√R in √(W/m). Elements refuse Bloch-periodic runs, whose
field is complex.

## Tests

- A 2 Ω resistor and a 20 pF capacitor across a parallel-plate line
  between TEM ports: S₂₁ = 2/(2 + Z₀Y) and S₁₁ = S₂₁ − 1 within 0.5 %,
  the energy balance closing within 0.5 %.
- A discrete port across the middle of the line sees both halves, Z₀/2:
  S₁₁ within 0.01 for 1 and 10 Ω.
- A row of line resistors along y, one per millimetre across a periodic
  cell, acts as a resistive sheet of η₀/2: |S₂₁| = |S₁₁| = 0.5 within
  0.005.
- A voltage source across the line launches Eₓ = V/d both ways, and a
  current source I Z₀/(2d), within 2 %.
- A diode across the line clips the forward swing and passes the other.

## Not yet

- **Voltage and current monitors**, ∫E·dl along a path and ∮H·dl around
  it: no solver has these outputs yet; they come with 3D, where they
  matter most.
- **Slanted edges** stay refused: a staircased slant would change its
  value with the mesh.
- **Multipin circuits**, with ports on several edges, wait for 3D.
