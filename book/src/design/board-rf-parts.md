# A board's RF parts: values as parameters

*Proposal, accepted and built 2026-12-24*; the
[KiCad boards](../project/geometry.md#kicad-boards) section documents it
as built. One addition: a re-import without `parameters` gives a new
part a parameter when the board's other parts have them. Step 1 of [a board's RF parts](roadmap.md) on the
roadmap: a board's resistors, inductors and capacitors keep their values
in `pcb_` parameters, so a sweep or the optimizer can retune a matching
network, and a re-import keeps what was set on each part rather than
making its element again.

## The pain

A KiCad board's two-pad R, L and C parts come in as
[elements](../project/geometry.md#kicad-boards) between their pads, their
values written into the elements as numbers. Three things go wrong for a
board with a matching network:

- **Retuning means editing elements.** A sweep or an optimization needs
  a parameter to vary. Today the user edits each element's value into a
  parameter by hand, part by part.
- **A re-import undoes it.** The import deletes its elements and makes
  them again, so a value made a parameter, a topology changed (a
  capacitor given its ESR in series) or an element left out of a setup
  is lost each time the board changes in KiCad.
- **Parts drop out silently.** A part whose value doesn't read, such as
  `TBD`, is left out without a note.

## How others do it

CST's PCB import lists the board's components by reference designator,
each assigned a part from a part library: a two-pin RLC part (a nominal
value, with parasitics), or a SPICE or Touchstone subcircuit. Values come
from the layout's database, can be loaded from a CSV by reference, and
the assignments stay with the reference designator. Only mounted parts
come in, and a zero-ohm part becomes a PEC short.

We take the reference designator as what a part's choices hang on, as
CST does. The part library and Touchstone models are step 2; parasitics
are an element's own fields already.

## Values as parameters

```
POST /api/projects/{id}/geometry/boards
{ "name": "rf", "file_name": "rf.kicad_pcb", "content": "(kicad_pcb …)",
  "parameters": { "thickness": true, "copper": true, "dielectric": true,
                  "parts": true } }
```

- A fourth kind of [board parameter](../project/geometry.md#kicad-boards),
  `parts`: each element the import makes gets its value from a parameter
  named by the part's reference, `pcb_<reference>` in lower case
  (`pcb_c1`, `pcb_l2`, `pcb_r12`), holding the file's value in the
  project's units of capacitance, inductance or resistance, described as
  *Board part C1: capacitance, from the board file*. The element's field
  is that name alone.
- One box for all of a board's parts, as for its stackup: no per-part
  choice. A part not to tune simply keeps its parameter unused by any
  sweep.
- A 0 Ω resistor stays a fixed 1 mΩ, with no parameter: it is a link, not
  a value to tune.
- As for the stackup, a name taken already gets `_2` and on, so a second
  board's parts are its own.

## Re-import keeps each part's element

A re-import keeps an element by its part: the element on part node
`C1`, named `C1`, is C1's, whichever board file made it.

- **Still there, same kind**: the element stays, with its name, topology,
  other fields, whether it is enabled and in which setups. Its pads'
  anchors follow the file. Its value follows the file as a board
  parameter does: a field that holds its `pcb_` parameter, or a plain
  number, takes the new value; a field you wrote an expression of keeps
  it, with a note.
- **Still there, another kind** (C1 was a capacitor and is now an
  inductor): its element is made again, with a note.
- **Gone** from the file, or now do-not-place: its element goes, and its
  parameter with it, unless something else uses it (it stays, with a
  note).
- **New**: its element is made as an import makes it.
- **An element deleted by hand comes back** on the next re-import, as the
  import can't tell a part you removed from a new one. To leave a part
  out, disable its part node or its element, which a re-import keeps, or
  mark it do-not-place in KiCad.
- **`parameters.parts`** on a re-import adds or removes the parameters as
  for the stackup: removed, each element takes its value as a number.
  The GUI's box comes checked when any of the board's elements holds a
  `pcb_` parameter.

## Notes for parts left out

The import's notes name every two-pad part left out, and why: a value
that doesn't read (`C7: value 'TBD' doesn't read as a capacitance`), no
value, more than two pads, or an element of that name elsewhere. Today
the first is silent.

## In the GUI

- The import and re-import dialog get a fourth box, *Part values*
  `pcb_c1, pcb_l2, …`, beside the stackup's three, checked as the board
  has them on a re-import.
- Nothing else changes: the parameters appear in the Parameters tab,
  where sweeps and optimizations pick them, and the elements in the tree
  under their parts.

## Not proposed

- **Per-part choice** of which values become parameters: one box, as for
  the stackup; an unused parameter costs nothing.
- **A part library** and S-parameter files: step 2, which this prepares
  by keeping each part's element, and later its model, by reference.
- **Tolerances** (C ± 5 %) as parameter ranges for the optimizer: they
  come from the part number, so with the library.
- **Values in KiCad written back** from tuned parameters: later, with the
  KiCad export of the HF PCB editor.
