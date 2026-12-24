# Tables, `interp` and `spline`

*Proposal, accepted and built 2026-12-24.* Phase 3 of [curves in point lists](curves.md),
and item 3 of the [geometry review](geometry-review.md): splines come as
an expression function over a table, not as a second kind of curve.

## The pain

- **Spline horns and tapers.** A smooth outline through six control
  points is written today either as hundreds of points or as a formula
  someone fitted by hand. An optimizer can't move "the third control
  point" of either.
- **Graded metasurfaces.** For metalenses, reflectarrays and transmitarrays,
  a unit cell is simulated once over its size. That gives a table of
  phase against size. Each copy then takes the size that gives the phase
  its place needs. Today that lookup can't be written, so these designs
  can't be built in the project.
- **Measured data in fields.** Examples are a varactor's capacitance
  against bias, or a bias waveform sampled by an instrument. The only
  way to write them now is a polynomial someone fitted.

**How others do it.** CST has a spline curve item with control points
that are expressions, in two modes: *interpolate through* and *between*
(a cage). HFSS has datasets, named tables of points that expressions
read through `pwl(dataset, x)` and a cubic form. Both store the data
apart from the geometry and look it up by name. We do the same, in our
expression language.

## The proposal

A **table** is a named grid of expressions, beside the parameters and
masks and sharing their names:

```json
{ "name": "horn", "description": "flare control points",
  "columns": ["x", "w"],
  "rows": [["0",  "1.2"],
           ["10", "w1"],
           ["25", "w2"],
           ["40", "6"]] }
```

Two functions read it. Each takes the value to look up, a **key column**
and a **value column**, which are written `table.column`:

| Function | Gives |
|---|---|
| `interp(x, t.key, t.value)` | `t.value` at `x`, joined by straight lines between rows |
| `spline(x, t.key, t.value)` | the same through a smooth cubic curve |

A smooth flare whose width follows the control points:

```json
{ "x": "40 * $u", "z": "spline(40 * $u, horn.x, horn.w) / 2",
  "u": { "segments": 64 } }
```

A curve that is no graph of x, such as a loop, takes a parameter
column, which is no different from any other column:
`x: "spline($u, path.s, path.x)"`, `z: "spline($u, path.s, path.z)"`.

A metalens's patch size, per copy, from a simulated unit cell:

```json
"size": "interp(lens_phase - 360 * floor(lens_phase / 360), cell.phase, cell.size)"
```

Here `lens_phase` is a parameter in `$i` and `$j`.

### Tables

- **Cells are expressions**, so a cell may name parameters. That is how
  an optimizer moves a control point: `w1` above is a parameter like any
  other. A sweep or optimization doesn't vary a table itself.
- **Cells are constant.** They may not use `$u`, `$t`, `$x`, `$y`, `$z`
  or the copy indices, directly or through parameters. So a table
  evaluates once per update into numbers, whatever reads it.
- **Columns** are named with identifiers, unique in the table. A table
  has 1 to 16 columns and 2 to 10 000 rows.
- **Units.** A number is in the project's units, as a parameter is.
  Rescaling units leaves tables as written, as it does parameters: the
  factor goes around the field that uses them.
- **An invalid cell** is accepted and reported on the cell, as a
  parameter's is. Every field that reads its column reports it too.
- **Deleting a table** that a field uses is refused (`used_by_fields`).
  It has no inline form. Renaming one renames it in the expressions that
  use it.
- **API.** `/api/projects/{id}/tables` lists, creates, patches and
  deletes tables, like `/masks`. The editor returns each cell's value
  with its source, as it does for fields.

### The functions

- **The key column must be strictly monotone**, rising or falling. Then
  one value is found for every `x`, and the same table looks up either
  way: phase from size, or size from phase. A key column that isn't
  monotone is an issue on the table and an error in the field.
- **Outside the key's range the result is an error** (`outside_table`),
  not a held end value. A metalens whose required phase falls outside
  what its cell covers should say so, not quietly take the last size.
  To wrap a phase, the expression does it: `φ - 360 * floor(φ / 360)`
  (not `fract`, which keeps a negative sign).
- **`spline` is a cubic Hermite curve through every row.** Its slope at
  a row is the difference across its neighbors, `(v₊ − v₋) / (k₊ − k₋)`,
  one-sided at the ends (Catmull–Rom, for keys that aren't evenly
  spaced). It is smooth to the first derivative, passes through each
  row and is local: moving one row changes only the two spans on each
  side of it. Like any cubic it may overshoot a little where the values
  turn: after rows 3 and 5, two rows of 5 rise slightly above 5 between
  them. Rows closer together hold it tighter. With two rows it is the
  straight line.
- **The first argument may vary**, with `$u`, the copy indices, `$t` or
  the coordinates, wherever the field allows them. The functions add no
  variables of their own. Varying fields are sampled by the editor
  before a job, so solvers need no change.
- **A column written anywhere other than a function's second or third
  argument** is an `invalid_expression` issue.

### The GUI

- A **Tables** tab in the bottom panel, beside *Masks*, lists the
  tables. Each is a grid of cells that edit as fields do, with rows and
  columns to add, remove and reorder.
- **Pasted text** (tab- or comma-separated, as from a spreadsheet or a
  sweep's export) fills a table. The first row becomes the column names
  if they aren't numbers.
- A **small plot** of any two columns shows `interp` and `spline`
  through the rows, so a shape can be read before it's used.
- The expression field's suggestions offer `table.column`.

## What it is not

- **No cage splines** (CST's *interpolate between*). They would be a
  second spline that passes through none of its points.
- **No closed (periodic) spline.** A closed outline is a stretch plus
  the polygon's straight closing side, or two stretches. It can come
  later, when asked.
- **No global spline** (natural or not-a-knot cubic). It is smoother,
  but moving one point moves the whole curve, and it overshoots more.
  Catmull–Rom is local and is the one form.
- **No two-dimensional tables** (lookup over two keys). A unit cell
  varied in size and rotation is two tables or a later proposal.
- **No per-copy columns.** Item 9 of the review, copies from a point
  source, gives each copy its own row. That is a separate proposal.
- **No table taken from results.** Making a table from a sweep's result
  (phase against size) would be the natural next step, but this
  proposal leaves it out.

## Phases

- **3a. Core.** Tables in the project and the engine, column references
  in the parser, `interp` and `spline` in the evaluator, the checks,
  rename and refusal on delete, the API and tests. The book's pages on
  parameters and expressions.
- **3b. GUI.** The *Tables* tab, paste, the plot and suggestions.
- **3c. Examples.** A spline horn whose control points an optimization
  moves, and a small graded metasurface that takes its sizes from a
  table, as test projects. They also check that a table's values reach a
  varying field.

## Decided

- Outside the key's range is an error, not the end value held.
- A key column is strictly monotone, rising or falling.
- `spline` is Catmull–Rom: local and C¹, not a natural cubic.
