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
