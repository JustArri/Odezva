# Grid masks

Status: proposed and built on 2026-12-21, from the next step of
[optimization goals](optimization-goals.md#next-a-grid-with-a-parameterized-mask),
as proposed: masks as their own kind beside parameters, `levels` and
`$m` from the start, the genetic algorithm first, and corners joined or
separated. How to use them is in [parameters](../project/parameters.md#masks),
[geometry](../project/geometry.md#masks-and-cell-states) and
[sweeps and optimizations](../project/sweeps-optimizations.md#masks).
What was built differs from the proposal below in a few details:

- Masks are a collection of their own (`/masks`), sharing names with
  the parameters, rather than a parameter `kind`.
- An array reads one through `"cells": { "mask": … }`, or `"states"`, an
  expression, rather than `mask` taking either.
- Corners have no `as-drawn` warning yet.
- Simulated annealing, binary BO and relaxation remain to do.

A cell is drawn once and copied into a grid by an
[array node](../project/geometry.md#copies). A **mask** says, copy by
copy, whether the copy is there, or which of a few **states** it takes.
The mask is a parameter of the project, so a sweep lists masks and an
optimization searches them. It serves:

- pixel antennas: a patch of on/off metal squares fed at one point;
- coding metasurfaces (1-bit, 2-bit): each cell one of 2 or 4 states,
  such as a loaded cell whose reactance the state picks;
- frequency-selective surfaces and pixelated filters;
- defects in periodic structures: a missing via in an EBG, a missing
  hole in a photonic crystal;
- datasets for [learned models](optimization-goals.md#learned-models-and-ai),
  which want many random masks over one cell.

## In the project

### A mask parameter

A new kind of parameter, beside the numbers of today: a grid of
integers, each from 0 to `levels − 1`.

```json
{ "name": "pixels", "kind": "mask", "size": [8, 8], "levels": 2,
  "symmetry": "C4v", "value": "0110100111..." }
```

- `size` is the grid's count per direction, as many as the array's
  steps; `levels` is 2 for on/off, 4 for 2-bit coding.
- `symmetry` ties cells together, so only the independent ones are
  stored and varied: `none`, `mirror-x`, `mirror-y`, `mirror-xy`,
  `C4`, `C4v` (8-fold, the square's whole group), `diagonal`. A C4v
  8 × 8 mask has 10 free cells instead of 64. A polarization-insensitive
  cell needs C4v anyway.
- `value` lists the free cells, one character per cell (`0`–`9`, then
  `a`–`z`), in a fixed order the page gives. It copies and pastes as one
  string, raw copy included, and goes in a sweep's list as one value.
- A mask has no unit and takes part in no arithmetic. It is read only
  through a copy's state below.

### An array reads a mask

An array node takes `mask: "pixels"`; its counts must equal the mask's
`size` (`invalid_request` otherwise). Each copy then has a **state**,
`$m`, from the mask at its indices:

- A copy in state 0 is **absent**: its objects, elements and outputs are
  left out, as a disabled node is. `"absent": false` on the array keeps
  state 0 present, for coding metasurfaces whose every cell exists.
- `$m` works in the contents' expressions as `$i` does, so states differ
  in more than presence: a load `C0 + $m * dC`, a slot length
  `max(0, $m - 1) * 0.4`, a patch rotated `90 * $m`.
- Without a mask, an array may still take an expression in its indices,
  `mask: "(($i + $j) % 2)"`: a checkerboard, a defect at one place.
  (`%` would be new; `2 * fract($i / 2)` works today.)
- Copies differ, so the model marks the array a pattern, as copies that
  use `$i` are, and no solver reduces a run by its lattice.

### Cells that meet at a corner

Two on-cells touching only at a corner make a contact of zero width,
whose current depends on the mesh, a known trouble of pixel antennas.
The array takes `corners`:

- `"join"`: a small square of metal at each such corner, the width
  given, so diagonal neighbors always connect;
- `"separate"`: each on-cell shrunk by a gap at its corners, so they
  never connect;
- `"as-drawn"` (default): no change, with a warning issue when an
  optimization varies the mask.

## Meshing

When one cell flips, the mesh should not move, or the cost changes by
meshing alone and a search chases noise. So a masked array is meshed
**as if every cell were present**, in its fullest state: its mesh lines
come from all copies, and the mask only decides the materials on them.
This is the fixed-mesh option optimizations have today, made automatic
for masks, and costs nothing extra since a mesh line at a missing cell's
edge is a line the present one needs anyway. Cells that touch are one
union already, so neighbors join without a seam.

## Searching masks

The searches of today, Nelder–Mead and CMA-ES, move real numbers;
rounding them to states works poorly. Masks need their own, through the
same ask/tell study and batches:

1. **A genetic algorithm** first: a population of masks, crossover by
   blocks of cells (neighbors stay together), mutation by flipping a few
   cells, and elitism. Its batches fill the GPUs, it needs no gradient,
   and it is the usual choice in the pixel-antenna and coding-metasurface
   papers. Symmetry shrinks its genome.
2. **Simulated annealing**, one flip at a time, for small masks or to
   polish a GA's best.
3. **BO for binary inputs** (a kernel over Hamming distance, as COMBO or
   BOCS do) when runs are expensive and the free cells few (≤ 40 or so).
4. **Relaxation**: a density per cell from 0 to 1, rounded at the end, as
   topology optimization does. It wants adjoint gradients, a later item
   of [optimization goals](optimization-goals.md#algorithms).

A study may vary masks and numbers together: the GA mutates the numbers
too (Gaussian steps), or the numbers are fixed per run of the GA.
Known masks are kept by their string, so a mask asked for twice runs
once.

## In the GUI

- A mask parameter shows as a grid of squares, its free cells clickable
  (cycling through the states, colored by state) and the tied ones drawn
  pale; random, clear, fill and invert buttons; and its string with raw
  copy and paste.
- The geometry views draw each copy in its state, absent copies as
  outlines.
- A study's points show their masks as thumbnails beside the cost, and
  the best point's mask can be applied to the project as a number's
  best value is.

## Elsewhere

- **CST** has no mask parameter; pixel designs are scripted in VBA,
  building one object per cell, and optimized by its GA or PSO over one
  parameter per cell.
- **HFSS** likewise scripts pixels and drives them from Optimetrics or
  external tools.
- Pixel-antenna and coding-metasurface papers mostly couple MATLAB or
  Python GAs to these solvers by scripting, with a fixed mesh as the
  remedy for meshing noise, and add a corner bridge or gap for diagonal
  contacts.

## Decided

1. The mask's form: the mask parameter above, or one numeric parameter
   per cell (simpler, no new kind, but 64 parameters for 8 × 8 and no
   symmetry).
2. States: on/off only first, or `levels` with `$m` from the start.
3. Search: the GA first, as above, or another of the list.
4. Corners: the three options above, or only `as-drawn` and `join` at
   first.
