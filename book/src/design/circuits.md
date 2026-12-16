# Circuits

An element that is a whole circuit: a bias network, a matching network, a
transformer, an amplifier's small-signal model, or a detector, solved with
the field at every step.

## What CST does

CST Microwave Studio's lumped elements include a *Spice Circuit*: a SPICE
file holding exactly one subcircuit with one or two terminals, the
element's pins. The voltage across the element (pin 1 − pin 2) and its
current couple the circuit to the field; pin 2 is the circuit's ground,
and a one-terminal subcircuit is measured from node 0. *Multipin lumped
elements* take Touchstone and SPICE files with more pins, each wired to a
multipin sub-element, to ground or left open. Larger schematics are Design
Studio's, coupled to the 3D model by co-simulation through ports.

Other field solvers do the same: Ansys HFSS and Keysight's EM tools
co-simulate with a circuit simulator; openEMS and Meep have no circuits.
Every circuit simulator solves the netlist by modified nodal analysis
with an implicit rule, trapezoidal or Gear, and Newton's method for
nonlinear devices, with junction voltages limited between iterations.

## What we do

A `netlist` element, CST's two-pin convention kept: node `1` is the pin
and node `0` the circuit's ground. In 1D the element is a square array of
the circuit of period `pitch` along `angle`, as a diode sheet is: each copy
sees V₁ − V₀ = E·pitch and carries J·pitch. Differences from CST:

- **A netlist of our own, in JSON.** Components are SPICE's: R, L, C, K
  (couplings), V and I, the four controlled sources E, G, F and H, and D,
  the same level-1 diode as the diode element, its parameters by name.
  Values are expressions in project units and may vary in time, so
  switches, varactors and pumped sources need no extra devices. A SPICE
  importer can map onto it later; the project holds the netlist itself,
  since projects are sent as snapshots.
- **Solved inside the field's step**, not by co-simulation: the field at
  the pin is a Thévenin source, V₁⁺ + cb Ī₁ = s·p·E_free, so the field and
  the circuit share one implicit step and no delay between them.
- **It starts from its DC operating point**, as SPICE's transient does
  unless told otherwise: capacitors open, inductors shorted, the pin
  shorted as the field at rest is. A bias network holds its bias from the
  first step, and the run sees only what the field adds.
- **Books of the deviation.** The energy balance counts the heat δu·δi
  and the energy ½ C δu², ½ δiᵀ L δi and a junction's ∫ δu dq of the
  deviation from the operating point, as a biased diode element does. A
  passive network's constant sources then give the field nothing; what a
  nonlinear or active circuit adds shows in `modulation`.
- **One pin.** Multipin circuits, with ports on element terminals, wait
  for 2D and 3D, where an element joins two points of the mesh.

```json
{ "name": "detector", "position": { "z": "50" },
  "circuit": { "type": "netlist", "angle": "0", "pitch": "1", "components": [
    { "type": "voltage_source", "name": "V1", "nodes": ["4", "0"], "value": "1" },
    { "type": "resistor", "name": "R1", "nodes": ["4", "5"], "value": "1000" },
    { "type": "inductor", "name": "L1", "nodes": ["5", "2"], "value": "100" },
    { "type": "diode", "name": "D1", "nodes": ["2", "0"],
      "parameters": { "saturation_current": "1e-9", "junction_capacitance": "0.05" } },
    { "type": "capacitor", "name": "C1", "nodes": ["1", "2"], "value": "10" } ] } }
```

## Solving

The unknowns are the node voltages at the end of the step and the
currents of voltage sources, controlled voltage sources, inductors and
the pin, averaged over the step. KCL holds for the mean currents, and
each component relates its mean current to its end voltages by the
trapezoidal rule in charge and flux, as the RLC element does:

- R: Ī = (G⁺u⁺ + i)/2; C: Ī = (C⁺u⁺ − q)/Δt;
- L: Φ⁺ = Φ + Δt (u⁺ + u)/2 and Ī = (L⁺⁻¹ Φ⁺ + i)/2, with the inductance
  matrix M = k √(L₁L₂) off the diagonal; k must stay below 1, so the
  matrix keeps its inverse;
- V and E: u⁺ = V(t⁺) or μ u_c⁺; I and G: Ī = (I⁺ + I)/2 or the like; F:
  Ī = β Ī_V; H: ū = r Ī_V, as a resistor relates its own;
- D: Ī = (I(u) + I(u⁺))/2 + (q(u⁺) − q(u))/Δt at the junction, inside its
  series resistance, its parallel capacitance across both.

A linear circuit takes one dense solve a step. Diodes add Newton
iterations, their junction voltages limited as SPICE's `pnjlim` limits
them. A conductance GMIN = 10⁻¹² S joins every node to ground, so no node
floats. A circuit with no unique solution (a loop of voltage sources and
inductors, a node joined only by current sources) fails the run and says
so.

## Checks

- Between two ports in the 1D FDTD, netlists of a series RLC, a
  transformer (k = 0.5) and each controlled source wired as a resistor
  match the analytic S of their admittance within 1 %, their books within
  0.5 %.
- A netlist diode reproduces the diode element driven into breakdown and
  forward bias to 10⁻⁶ of the peak field.
- A biased detector (1 V through 1 kΩ and a choke, a DC block to the pin)
  leaves the field untouched at rest, closes its books within 0.1 % and
  gives the field no more than 10⁻⁴ of what it took.
- A series RLC turned into a netlist in the GUI gives the RLC element's S
  to the last digit.
