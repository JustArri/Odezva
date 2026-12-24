# A board's RF parts: diodes

*Proposal, accepted and built 2026-12-24*; the [KiCad
boards](../project/geometry.md#kicad-boards) section and [part
models](../project/elements.md#part-models) document it as built. Step 3 of [a board's RF parts](roadmap.md) on
the roadmap, after [values as parameters](board-rf-parts.md) and
[measured models](board-part-models.md): a board's diodes (ESD
protection, detectors, varactors, PIN switches) come in as
[diode elements](../project/elements.md#diodes) between their pads, with
their SPICE parameters from KiCad's simulation fields or from their
makers' SPICE models in the part model library.

## The pain

A board's diodes are left out today: only R, L and C become elements.
An RF board has them where they matter most. An ESD diode at the
antenna port adds its junction capacitance to the match; a detector's
diode is the load the matching network was made for; a varactor tunes a
filter; a PIN diode switches a path. Users then place diode elements by
hand, copying parameters from datasheets, and a re-import doesn't know
them.

## How others do it

- **KiCad** describes a diode for its simulator with fields on the
  symbol, which footprints carry too: `Sim.Device` `D`, and either
  `Sim.Params` with SPICE's names (`is=4e-9 n=1.05 rs=13 cjo=0.14p`) or
  `Sim.Library` and `Sim.Name`, a `.model` in a library file. `Sim.Pins`
  maps the symbol's pins to the model's, as `1=K 2=A`.
- **Makers** publish SPICE models: a `.model BAT15-03W D(IS=… RS=…
  CJO=…)` line, per part number.
- **CST's PCB import** assigns a diode a SPICE subcircuit part from its
  library; **ADS** reads makers' SPICE models into its diode element.

We take both of KiCad's ways, and a maker's `.model` goes into the part
model library beside the Touchstone files, by part number.

## Diode parts

A footprint is a diode part when its `Sim.Device` is `D`, or, without
one, its reference starts with `D`, and two of its pads are its anode
and cathode:

- **Its pads**: by `Sim.Pins` (`1=K 2=A`, pin numbers being pad numbers);
  without it, pads named `A` and `K`; else pad 1 the cathode and pad 2
  the anode, as KiCad's diode symbols and footprints number them.
  `Sim.Pins` naming two pads of three (a SOT-23 with one pin unused) is
  a two-pad diode; a dual diode (BAT54S) is more than two pads, left out
  with a note, for step 4.
- **Its element** runs from the anode's pad to the cathode's, `angle` 0,
  on its part node, named by its reference, as an R, L or C part's does.
- **Its parameters**, in this order:
  1. a [part model](board-part-models.md) of its part number that is a
     SPICE diode, when the library has one;
  2. its `Sim.Params`, read by SPICE's names;
  3. SPICE's defaults, the part listed in the board's `ideal_parts`
     warning as a diode with no model.

  `Sim.Library` files are not read (the editor never reads the user's
  disk); a part with `Sim.Name` and no part number takes `Sim.Name` as
  its part number, so the library's `.model` of that name, loaded as a
  part model, serves it.
- **Parameters we don't model** (temperature scaling `eg`, `xti`; noise
  `kf`, `af`; high injection `ikf`; recombination `isr`, `nr`) are read
  and dropped, with a note naming them once per part.

## SPICE diode models in the library

`PUT …/part-models/{number}` takes a SPICE model as well as a
Touchstone file: content with a `.model <name> D(…)` line is read as one.

```
PUT /api/projects/{id}/part-models/BAT15-03W
{ "file_name": "BAT15.lib", "content": ".model BAT15-03W D(IS=1.1e-7 N=1.05 RS=2.5 CJO=0.26p …)" }
```

- A file of several models gives the one whose name is the part number,
  else the only one; continuation lines (`+`) and `;`/`*` comments are
  read. Values take SPICE's suffixes (`p`, `n`, `u`, `m`, `k`, `meg`).
- The library lists it as a `diode` model with its parameters.
- **A diode element naming a SPICE model** takes its parameters from it,
  each one the model gives in place of its own field; fields the model
  leaves out keep the element's (bias, temperature, `shunt_conductance`,
  `parallel_capacitance` for the package).
- **A Touchstone model on a diode element** makes it the linear block
  the file measured, at the bias it was measured at, with a warning that
  the diode's nonlinearity is lost; a SPICE model on an R, L or C
  element is not used, with a warning.

## Re-import

As for R, L and C ([step 1](board-rf-parts.md#re-import-keeps-each-parts-element)),
a diode part keeps its element by reference: its bias, temperature and
the rest you set stay; its pads follow the file, and each parameter that
holds a plain number takes the file's value, one you made an expression
keeping it, with a note. A part that changed from a diode to a capacitor
or back gets a new element, with a note.

## Not proposed

- **Diode values as `pcb_` parameters**: a diode has a dozen
  parameters, tuned by choosing another part, not by sweeping one; the
  `parameters.parts` box stays R, L and C.
- **Bias from the board's DC network**: the solvers have no DC solution.
  A diode's `bias` is set on its element, as an ideal bias tee holds it,
  and kept across re-imports.
- **PIN diodes' conductivity modulation**: level 1 has only the transit
  time's stored charge. A PIN diode switch is better described by its
  maker's S-parameters at its on and off bias, as a Touchstone model.
- **Transistors and other parts of more than two pads**: step 4.
- **Reading `Sim.Library` files** named in the board: the user loads
  the `.model` as a part model.
