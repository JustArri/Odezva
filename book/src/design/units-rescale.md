# Units rescale

Changing a unit used to keep every number and change its meaning. Rescaling
rewrites the fields instead, so the project describes the same physical
problem in the new units.

## How a field is rewritten

The field's quantity gives a factor *k*, the old unit over the new one:
from mm to cm *k* = 0.1.

- A **plain number** is multiplied out and written to 12 significant
  digits: `2` becomes `0.2`.
- An **expression** keeps its text and gets wrapped as `(…) * k`. Its
  variables `$x`, `$y`, `$z` (lengths) and `$t` (time) must still read in
  the old units, so each becomes `($z * r)`, where *r* is the new unit over
  the old one.
- A rewrite of a **rewritten expression** merges the factors instead of
  nesting them: `(w + 2) * 0.1` rescaled by 10 gives `w + 2` again. A
  variable's factor that comes back to 1 is dropped too. So switching back
  and forth leaves the text as it was, and undo is just a rescale back.

Parameters are not rewritten. A parameter has no quantity: `w = 3` may be
a length in one field and a count in another. The factor goes on the field
that uses it. A user who wants the parameter itself converted can edit it
and drop the factors.

Setup settings are the one place the editor does not know the quantity,
since only the solver knows its settings (see
[solver-agnostic projects](project-model.md)). The client passes
`setting_quantities` from the job service's `/solvers`. A setting with
no quantity there keeps its text and is reported back, so nothing changes
silently.

## Compared with others

- **CST** multiplies every expression that uses a changed unit by the
  unit factor, so values stay the same. We do the same, but plain numbers
  are converted outright instead of getting `* factor`. CST has no separate
  "keep the numbers" switch; we keep `PUT /units` for scripts that want the
  numbers reinterpreted, for example when a file was written in the wrong
  unit.
- **COMSOL** stores units with each value (`2[mm]`), so a unit change never
  rewrites anything. That is cleaner, but it puts units into every
  expression, and our expressions are plain numbers in project units.
- **openEMS** scripts take one `unit` factor for all geometry. Changing it
  rescales the whole geometry, the opposite of keeping values.
