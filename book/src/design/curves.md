# Curves in point lists

*Proposal, 2026-12-24; phases 1 and 2 built, with wires.* Item 3 of the [geometry review](geometry-review.md),
and the decision of 2026-12-24 that a curve lives inside a point list
rather than as a node of its own.

## The pain

A Vivaldi's exponential flare, a spiral, a Klopfenstein taper or a
spline horn is written today as hundreds of points, which no one can
edit or optimize: changing the flare rate means rewriting them all.
CST has analytical curves (x(t), y(t), z(t) over a range); HFSS has
equation-based curves; both sample them into a polyline.

## The proposal

A **stretch** is one entry of a point list whose coordinates are
formulas in `$u`, with the range `$u` runs over:

```json
{ "kind": "polygon", "points": [
    { "x": "0", "z": "0" },
    { "x": "L * $u", "z": "w0 / 2 * exp(a * L * $u)",
      "u": { "from": "0", "to": "1", "segments": 64 } },
    { "x": "L", "z": "0" } ] }
```

- The entry stands for `segments + 1` points, at `$u` = `from` to `to`
  in equal steps, both ends included. The edges between them are
  straight.
- `from` and `to` are expressions (parameters, copy indices), 0 and 1
  when absent; `segments` is a whole number from 1 to 4096, 32 when
  absent. One opinionated way:
  equal steps in `$u`; a curve that needs finer sampling somewhere takes
  a `$u` that runs faster there.
- `$u` is allowed only in a stretch's own `x`, `y` and `z`, directly or
  through parameters; anywhere else it is an `invalid_expression` issue,
  as `$i` is outside a copy. `$t` stays time.
- A stretch takes no `through`, `fillet` or `chamfer`: it is already a
  curve. The entry after it may still bevel its own corner.
- Polygons and their holes, paths, sheets' profiles (so extrudes and
  revolves) and straight wires take stretches. A wire along the axes
  takes none, as an axis-aligned staircase of 64 points is no curve. A
  wire's path holds the same entries as a polygon's, without `through`,
  `fillet` or `chamfer`.

### Anchors

Features count list entries, not samples: `corner k` of a polygon is
entry k, and a stretch's corner is its first sample, its `side k` the
straight side after its last. A stretch adds `corner k end`, its last
sample, so a feed can anchor at either end of a flare. Entries after a
stretch keep their numbers, so adding samples never moves an anchor. A
wire's `points[k]` counts entries the same way, with `points[k] end` at a
stretch's last sample.

### The engine

`$u` joins the variables. A field that uses it is evaluated once per
sample, as one using `$i` is once per copy: the value at a `$u` with the
copy indices set. Nothing else changes for solvers: they see points.

### What it is not

- No separate curve node and no second curve form: splines come later
  as an expression function over a table (`spline($u, table)`), with
  `interp(table, x)` for the graded metasurfaces; both wait on tables as
  parameters, a separate proposal.
- No adaptive sampling: an agent must be able to predict the points.

## Phases

1. Core: the `u` field on point-list entries, `$u` in the engine,
   sampling in the model, the checks, the anchors; tests; the book's
   point-list section.
2. GUI: a point list's row shows a stretch as its formulas and range,
   with *Stretch in $u* in its menu; the canvas and 3D view draw the
   samples, which the editor sends as a node's `sampled` shape, since
   only it evaluates expressions.
3. Tables as parameters, `interp` and `spline`: a
   [proposal of its own](tables.md).

## Decided

- `segments` is a fixed count, not a chord tolerance: an agent knows the
  points it gets.
- `from` and `to` default to 0 and 1, so the common case gives only
  `segments`.
- A stretch's own end is `corner k end`; no middle feature, as `$u`
  halfway is no sample when `segments` is odd.
