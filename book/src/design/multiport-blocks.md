# A board's RF parts: multiport blocks

*Proposal, accepted 2026-12-24*, with named states added; built
2026-12-24. Step 4 of [a board's RF parts](roadmap.md) on
the roadmap, after [values](board-rf-parts.md), [measured
models](board-part-models.md) and [diodes](board-diodes.md): parts of
more than two pads (baluns, filters, diplexers, couplers, RF switches)
run as their makers' N-port S-parameter files, coupled across their pads
in the 3D field.

## The pain

A balun, an LTCC filter or a diplexer is one part with three to six
pads, and what it does is the coupling between them: a 2.4 GHz filter's
S₂₁ through its passband, a balun's two outputs 180° apart. Today such a
part gets no element: its pads are bare copper, and the board's
simulation sees an open circuit where the filter is. A [Touchstone
block](touchstone-blocks.md) has one port, and an element joins two
points.

## How others do it

- **CST Microwave Studio** has *multipin lumped elements*: a Touchstone
  or SPICE file of more pins, each pin wired to a multipin
  sub-element, to ground or left open. Its PCB import assigns such a
  part to a component by reference designator.
- **Ansys and Keysight** couple a field model to a circuit simulator
  through ports, the part's file then in the circuit (co-simulation).
- **Fitting**: an N-port's Y(s) is fitted with **poles common to all
  its entries** (Gustavsen's vector fitting), and its passivity is
  enforced by perturbing the residues until Re Y(jω) has no negative
  eigenvalue at any frequency; every circuit tool that steps a
  Touchstone file in time does this.

We do CST's: the block inside the field's step, as our one-ports and
circuits are, not co-simulation.

## Multiport elements

An element whose circuit is a Touchstone block of N ports has N
**ports**, each a path of grid edges as a 3D element is, in the file's
port order, in place of `position` and `end`:

```json
{ "name": "FL1",
  "ports": [ { "position": { "anchor": { "node": "rf", "at": "FL1.1" } },
               "end": { "anchor": { "node": "rf", "at": "FL1.2" } } },
             { "position": { "anchor": { "node": "rf", "at": "FL1.3" } },
               "end": { "anchor": { "node": "rf", "at": "FL1.2" } } } ],
  "circuit": { "type": "touchstone", "parameter": "s", "ports": 2,
    "reference_impedance": 50, "frequencies": […], "values": […] } }
```

- **`values`** hold one N×N matrix per frequency, row by row, as the
  core's Touchstone reader gives them; `ports` is N, at most 8. A
  one-port block stays as it is, with `position` and `end`.
- **Each port's device** sits on its path's middle edge, as a one-port's
  does, and sees V = E Δ there and carries its current; the rest of each
  path is perfect wire. Ports may share an end, as ports of a part share
  its ground pad, but no edge.
- **3D only.** In 1D a sheet has one port; 2D's in-plane elements could
  take them later, with a use. Solvers declare `multiport_blocks`.

## Fitting

Y(s) = G + sC + Σₖ Rₖ/(s − pₖ), G, C and every Rₖ N×N, the poles pₖ
shared by all entries:

- **The data become Y** from S (Y = (I − S)(I + S)⁻¹/Z₀), Z or Y; S
  whose I + S is singular at a frequency (two ports joined by a short)
  is refused.
- **The order is searched** as for one-ports: the lowest, from 0, whose
  RMS error in S over all entries is within `error_limit` (0.01), up to
  `max_order` (10, at most 40); past that, the best found.
- **Passivity is enforced**: G and C made positive semidefinite, then
  the residues perturbed, by least squares weighted to change S least,
  until the eigenvalues of Re Y(jω) are not negative on a dense grid from
  0 to twice the data's last frequency, at the band edges and between
  the poles. A fit that stays active after 20 passes is refused
  (`out_of_range`), naming its worst frequency.
- **A file that is not reciprocal** (Sᵢⱼ ≠ Sⱼᵢ beyond 0.01) is fitted as
  it is, with a warning: an active part's or a measurement's error.
- The model lists the fit with the element as `block_fit`, as for a
  one-port, its matrices row by row.

## Solving

Each port's current is the block's: Ī = G(E⁺ + E)/2 + C(E⁺ − E)/Δt +
Σ Re wₖ(iₖ⁺ + iₖ)/2, with the poles' states updated as a one-port's, now
vectors. The N ports' edges then hold one linear system, each port's
E⁺ its free update less its current's share: an N×N solve per step,
factored once when nothing varies in time.

- **On the GPU** the block goes the way of diodes and circuits: the CPU
  solves it from the E the GPU gathers and puts its E⁺ back, one step a
  batch. A kernel of the affine map can follow once a board needs it.
- **The energy balance** counts what the block takes as absorbed, as for
  a one-port: the books close once it has let go.

## A board's multipin parts

A footprint of more than two pads, not a diode, whose part number has a
model of N ≥ 2 ports in the library, gets a multiport element on its part
node, named by its reference:

- **Which pad is which port** is the part model's, since every part of
  that number has the same pins: `pads`, one pad number per port in the
  file's order, and `reference`, the pad every port is measured against.
  Without `reference`, the footprint's pad on a net whose name holds
  `GND`; a part with none, or with a port's pad missing, gets no
  element, with a note.
- **Each port** runs from its pad to the reference pad.
- **A two-port on a two-pad part** stays step 2's series or shunt
  impedance; given `pads` and `reference` on a part of three pads, it is
  a two-port block.
- **A multipin part without a model** gets no element and no warning:
  connectors and ICs are multipin parts too. The parts list shows it, so
  a part number can be given its file.
- **Re-import** keeps the element as for two-pad parts: its ports follow
  the pads, and what you set on it stays.

```
PUT /api/projects/{id}/part-models/LFB182G45CGFD436
{ "file_name": "LFB182G45CGFD436.s3p", "content": "…",
  "pads": ["1", "3", "4"], "reference": "2" }
PATCH /api/projects/{id}/part-models/LFB182G45CGFD436
{ "pads": ["1", "3", "4"] }
```

`PATCH` changes `pads` and `reference` without the file.

## Named states

An RF switch, or any part with settings, has a file per state. A part
model holds them as **named states**, one file each, for every part of
that number:

```
PUT /api/projects/{id}/part-models/PE42420/states/RF1
{ "file_name": "pe42420_rf1.s3p", "content": "…" }
PUT /api/projects/{id}/part-models/PE42420/states/RF2
{ "file_name": "pe42420_rf2.s3p", "content": "…" }
```

- A model has its plain file or its states, not both; every state has
  the same number of ports, sharing `pads` and `reference`. `DELETE
  …/states/{name}` removes one.
- **Each element picks its state**: `state: "RF2"` beside `model`. One
  without, or naming a state the model lacks, runs the model's first
  state, with a warning naming it, so a run never picks one silently.
- **Shown**: the parts list and the part's panel show the state and its
  file (*state RF1 · pe42420_rf1.s3p*), with a selector of the model's
  states; the model's element lists it.
- A re-import keeps an element's state.
- Stepping through states in a sweep waits for sweeps over choices,
  with the [discrete optimizer](roadmap.md).

## In the GUI

- The board's parts list shows multipin parts with their pads; a part
  number whose model has more than one port gets a row of pad choices,
  one per port, and the reference pad.
- The model's view of the element draws each port's path.

## Phases

1. **Fitting**: matrix vector fitting with common poles and passivity
   enforcement, tested on analytic networks (an LC low-pass two-port, a
   λ/4 coupler, a three-port divider) and on noisy data.
2. **Multiport elements** in the project and the model, and in the 3D
   solvers, CPU and GPU: a two-port block between two discrete ports
   matches the file's S within 1 %, and a lumped π filter built of RLC
   elements agrees with the same filter as a block.
3. **Board parts**: pads, reference, named states, the parts list and
   re-import.

## Not proposed

- **Multipin netlist circuits** (a SPICE subcircuit of many pins): they
  share the solving, and wait for a use.
- **Chip antennas**: a block doesn't radiate. A chip antenna is
  geometry, drawn or imported, with its maker's matching network as
  parts.
- **Switches' states from their control pins' voltages**: the state is
  picked by name, not derived from a bias network.
- **Mixed-mode (differential) files**: the file's single-ended ports
  only.
- **More than 8 ports**: the per-step solve and the fit grow fast; no
  board part needs more.
