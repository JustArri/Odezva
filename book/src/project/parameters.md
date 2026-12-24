# Parameters

A parameter is a named expression that other fields use: `d = 10`, then an
object's end is `30 + d`. Changing `d` changes everything that uses it, which
is how you study variations of a design.

```json
{ "name": "d", "expression": "10", "description": "slab thickness" }
```

- **Names** are identifiers (letters, digits and underscores, not starting
  with a digit), unique in the project, and not one of the built-in
  constants (`PI`, `C_0`, …).
- **Expressions** may use other parameters, in any order; a cycle (`a = b`,
  `b = a`) is an error on both.
- An invalid expression is accepted and reported in the parameter's value,
  so you can fix it later; fields using it report it too.
- A parameter may use `$t`, `$x`, `$y` or `$z`. Whether that is allowed
  depends on where it is used: a material property may vary, an object's
  position may not (see
  [application variables](expressions.md#application-variables)).
- Editing a parameter re-evaluates every field that uses it. The editor's
  `Parameters` event carries the parameters; clients refetch the rest.
- Deleting a parameter that fields or other parameters use is refused
  with `used_by_fields` (409), its `users` listing them
  (`object 'board/patch'`, `parameter 'h'`). Deleting it with
  `?inline=true` puts its value in their place, so they keep their
  values: `2 * w` becomes `2 * 0.5`, a negative value in parentheses,
  and a parameter that varies with `$i` and the like puts its
  expression, in parentheses. The answer's `inlined` lists the
  rewritten expressions; creating the parameter again with them as
  `restore` puts its name back, which is how the GUI undoes it. The GUI
  asks first, offering *Replace with 0.5 and delete*.
- A parameter a [sweep or optimization](sweeps-optimizations.md) uses
  cannot be deleted (`in_use`), inline or not.

## Masks

A mask is a grid of cell states, beside the parameters and sharing their
names: an [array](geometry.md#masks-and-cell-states) reads it, copy by
copy, to leave copies out or to set their state. Sweeps list masks and
optimizations search them, as they do parameters
([sweeps and optimizations](sweeps-optimizations.md#masks)).

```json
{ "name": "pixels", "size": [8, 8], "levels": 2, "symmetry": "mirror-x",
  "value": "10100110010110100110100110010110" }
```

- `size` is the cells per direction, one to three, as many as the
  array's steps; at most 10 000 cells.
- `levels` is the states a cell takes, from 2 (on and off, the default)
  to 36: 4 for a 2-bit coding metasurface.
- `symmetry` ties cells together, so only the free ones are stored and
  varied: `none` (the default), `mirror-x` (across the middle of the
  first direction), `mirror-y` (of the second), `mirror-xy` (both),
  `diagonal` (`i` and `j` swapped), `c4` (quarter turns) and `c4v` (the
  square's eight symmetries). The square ones need as many cells in both
  directions. A C4v 8 × 8 mask has 10 free cells.
- `value` holds the free cells' states, one character each, `0`–`9` and
  then `a`–`z`, `i` fastest, then `j`, then `k`, each free cell being
  the first of those tied to it. Spaces are dropped and letters made
  lower case. Left out when creating, every cell starts in its top
  state.
- The editor gives each mask's `free` count, `states` (every cell's,
  in the same order) and `free_cell` (for every cell, the place of the
  free cell it follows in `value`).
- Changing `size`, `levels` or `symmetry` without a value keeps the
  states of the cells that are still there; new cells start in the top
  state.
- A mask's name is unique among parameters and masks. Renaming it
  renames it in the arrays, sweeps and optimizations that use it;
  deleting one in use is refused.

`/api/projects/{id}/masks` lists, creates, patches and deletes them.
In the GUI, the **Masks** tab of the bottom panel draws each mask as a
grid: click a free cell to step its state; tied cells are pale.
*Random*, *Clear*, *Fill* and *Invert* set every cell, and the value
copies and pastes as text.

## Tables

A table is a named grid of expressions, beside the parameters and
sharing their names. Expressions read it two columns at a time: a
**key** column to look along and a **value** column to read, written
`table.column`.

```json
{ "name": "horn", "description": "flare control points",
  "columns": ["x", "w"],
  "rows": [[0, 1.2], [10, "w1"], [25, "w2"], [40, 6]] }
```

| Function | Gives |
|---|---|
| `interp(x, t.key, t.value)` | `t.value` at `x`, joined by straight lines between rows |
| `spline(x, t.key, t.value)` | the same through a smooth curve through every row |

- **Cells are expressions** and may name parameters: `w1` above is a
  parameter, so a sweep or an optimization moves that control point.
  A cell may not use a variable (`$u`, `$t`, `$x`, `$i`, …), directly
  or through a parameter, so a table is constant.
- **Columns** are identifiers, unique in the table: 1 to 16 of them,
  and 2 to 10 000 rows. A plain number may be sent as a number.
- **The key column must be strictly rising or falling**, so the same
  table looks up either way: phase from size, or size from phase. The
  editor's `keys` says which columns can be keys.
- **Outside the key's range** the expression has the error
  `outside_table`, rather than the end value held: a lookup that runs
  off its table should say so. To wrap a phase, write it in the
  argument: `φ - 360 * floor(φ / 360)` (not `fract`, which keeps a
  negative sign).
- **`spline`** is a cubic through every row (Catmull–Rom), its slope at
  a row the difference across its neighbors, one-sided at the ends.
  Moving one row changes only the two spans on each side of it. Like
  any cubic it may overshoot a little where the values turn; rows
  closer together hold it tighter. With two rows it is a straight line.
- **The argument may vary** with whatever the field allows: `$u` in a
  [stretch](geometry.md), the copy indices in an array, `$t`
  or the coordinates in a material. Other errors (no such table or
  column, a cell with no constant value, a key column that turns) are
  `table` errors on the expressions that read it.
- **Units:** numbers are in the project's units, as a parameter's are,
  and rescaling the units leaves tables as written: the factor goes
  around the field that reads one.
- **Renaming** a table, or a column in place (`columns` with as many
  names and no `rows`), rewrites the expressions that read it.
  Deleting a table that expressions read is refused with
  `used_by_fields`, its `users` listing them.

A smooth flare drawn by a [stretch](geometry.md) through the
control points, and a metalens's patch size per copy from a simulated
unit cell, with `lens_phase` a parameter in `$i` and `$j`:

```json
{ "x": "40 * $u", "z": "spline(40 * $u, horn.x, horn.w) / 2",
  "u": { "segments": 64 } }
"size": "interp(lens_phase - 360 * floor(lens_phase / 360), cell.phase, cell.size)"
```

`/api/projects/{id}/tables` lists, creates, patches and deletes them; the
editor's `Tables` event carries them.

