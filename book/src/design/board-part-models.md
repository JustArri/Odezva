# A board's RF parts: measured models

*Proposal, accepted and built 2026-12-24*; [part
models](../project/elements.md#part-models) documents it as built. One
change: a sweep or optimization varying a value that a model makes unused
warns on the element (`model_ignores_value`), not on the sweep or study.
Step 2 of [a board's RF parts](roadmap.md) on the roadmap, after [part values as parameters](board-rf-parts.md): a
board's two-pad parts simulate as their makers measured them, from the
S-parameter files the makers publish, and fall back to their ideal value,
with a warning, when there is no file.

## The pain

A 1 nH chip inductor is not 1 nH at 5 GHz: its self-resonance, its
winding's loss and its pads change it, and a 0402 capacitor has an ESL
that turns it inductive above a few GHz. A matching network tuned with
ideal R, L and C misses where it lands on the board. Makers publish what
the part really does as Touchstone files, usually a two-port measured
with the part in series between two lines (`.s2p`), often a second one
with the part in shunt to ground. Today the project can take a one-port
Touchstone block on any element, but not a board part's two-port file,
and nothing ties a file to a part number shared by many parts.

## How others do it

- **CST's PCB import** assigns each component, by reference designator,
  a part from a part library: an RLC part, or a SPICE or Touchstone
  subcircuit; a two-pin Touchstone part becomes a lumped element between
  the pins, a 2n-pin one an array of them.
- **Keysight ADS, Ansys and Cadence** take makers' component libraries
  (Murata, TDK, KEMET, Coilcraft) keyed by part number, with the series
  and shunt measurements as separate models of one part.
- **KiCad** has no field for S-parameter files; its simulator's fields
  are `Sim.Device`, `Sim.Params` and the SPICE library's. Part numbers
  travel as user fields, usually `MPN` or `Manufacturer Part Number`.

We take the part number as the key, as the circuit tools do, and keep
the element CST would make.

## Part models: a library by part number

The project gets a **part model library**: each entry a part number and
its measured network, as the file gave it.

```
PUT /api/projects/{id}/part-models/GRM1555C1H100JA01
{ "file_name": "GRM1555C1H100JA01.s2p", "content": "! Murata …\n# GHz S MA R 50\n…" }
```

- The core reads the file: Touchstone version 1 or 2.0, a one-port or a
  two-port, S, Y or Z in any format and frequency unit. Agents send the
  file's text; the GUI sends what the user picked. The project keeps the
  network it read (frequencies, the matrices, the reference impedance)
  and the file's name, not the file.
- **One part number, one model**, shared by every part of that number on
  every board. A second file for it replaces the first.
- `GET …/part-models` lists them, each with the parts that use it;
  `DELETE …/part-models/{number}` removes one, its parts then ideal.

## Which parts use it

- **The part number** comes from the footprint's first field of `MPN`,
  `Manufacturer Part Number`, `Manufacturer_Part_Number` or
  `PartNumber` (KiCad copies a symbol's fields to its footprint). A part
  without one can be given one in the GUI, on its part node.
- **The element names the model**: a board part's element gets
  `model: "<part number>"` beside its circuit. Its circuit stays the
  ideal R, L or C from step 1, the stand-in used when the library has
  no model of that number. Any element may name a model, not only a
  board's.
- A re-import keeps a part's model as it keeps its element; a new part
  number in the file replaces it.

## From a two-port to the element

The element is one lumped impedance between the part's pads, as in step
1, so a two-port measurement becomes the impedance Z(f) it shows:

- **Measured in series** (S₂₁ ≈ 1 − S₁₁, S₁₁ ≈ S₂₂): Z = 2Z₀ (1 − S₂₁)/S₂₁.
- **Measured in shunt** (S₂₁ ≈ 1 + S₁₁): Y = 2 (1 − S₂₁)/(Z₀ S₂₁), Z = 1/Y.
  Makers publish both; a shunt measurement carries the ground path of
  the test fixture, so it gets a note saying it was used as a series
  element.
- **Neither**, within 0.05 in |S|, or a file of more than two ports:
  the model is not used, its parts stay ideal, with a warning naming
  the file and the check it failed.
- **A one-port** is the element's impedance as it stands.

S₂₁ and S₁₂ are averaged. The impedance then goes through the
[Touchstone block](touchstone-blocks.md) fit, rational and passive, as
any one-port block does, with its `max_order` and `error_limit`.

## Warnings

- **`ideal_parts`**: one warning per board listing every part whose
  element runs on its ideal value (`C3, C4, L1: no measured model`), so
  a run on ideal parts is never silent.
- **`model_band`**: a model whose frequencies don't cover the setup's
  band, naming the part number and both ranges. The fit extrapolates
  past the data, which a model of a part should not be trusted for.
- A model whose element's value is swept or optimized: the parameter
  changes nothing while the model is used, so the sweep or study warns
  (`pcb_c1 feeds only elements with measured models`).

## In the GUI

- **The board's panel lists its parts**: reference, kind, value, part
  number and model (*measured: file name*, or *ideal*), with a button
  to pick a file for a part number.
- **Picking several files** matches each to a part number by its file
  name (`GRM1555C1H100JA01.s2p` to `GRM1555C1H100JA01`), the rest asked
  for one by one.
- The import's notes and the warnings show which parts are ideal.

## Steps after this

- **Tuning a part with a model** picks among part numbers: the
  [discrete optimizer](roadmap.md), over a series of part numbers given
  by the user.
- **Diodes** from `Sim.Device` D (step 3) and **parts of more than two
  pads** with multiport blocks (step 4).

## Not proposed

- **Reading files from paths** in a footprint field: projects are
  snapshots and the editor never reads the user's disk; the GUI or the
  agent sends the file.
- **Fetching models from makers' sites** by part number: the user
  brings the files.
- **The fixture's de-embedding** for shunt files: the note says what
  was used.
- **One-port `touchstone` circuits moving into the library**: they stay
  as they are, data on one element; the library is for parts shared by
  number.
