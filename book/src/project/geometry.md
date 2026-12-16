# Geometry

The geometry is a tree: objects (`geometry` in projects and models), each
a shape made of a material, in optional groups (`groups`). Both carry a
transform.

```
Object { name, material, shape, enabled?, transform?, parent?, index? }
Group  { name, enabled?, transform?, parent?, index? }

shape
├── box      { min, max }                        1D: a segment of z; 2D: a rectangle
├── polygon  { points: [Point] }                 2D, at least 3 points
├── circle   { center, radius }                  2D
├── ellipse  { center, radii: { x, z } }         2D
└── ring     { center, inner_radius, outer_radius,
               start_angle?, end_angle? }        2D: an annulus, or a sector of one
```

```json
{ "name": "slab", "material": 2,
  "shape": { "type": "box", "min": { "z": "30" }, "max": { "z": "30 + d" } } }
```

```json
{ "name": "bend", "material": 3,
  "shape": { "type": "ring", "center": { "x": "32", "z": "6" },
             "inner_radius": "4", "outer_radius": "6",
             "start_angle": "0", "end_angle": "120" } }
```

- Points give a coordinate for each axis of the project's dimension and no
  other: `{ "z": … }` in 1D, `{ "x": …, "z": … }` in 2D (see
  [Domain](domain.md#axes)). A missing or extra coordinate is refused
  (400), as in "min gives x, which 1D projects do not have".
- 1D has boxes only; other shapes are refused (400, `dimension_mismatch`).
- Lengths are constant lengths; angles constant angles in degrees. On every
  axis a box's `min` must be below its `max` (otherwise `invalid_interval`).
  Issues name fields by their path: `min.z`, `center.x`, `points[2].z`,
  `radii.x`.
- **Angles** turn +x towards +z: counterclockwise in the GUI, which draws x
  to the right and z up.
- A **ring** is whole without angles; with both it is the sector from
  `start_angle` counterclockwise to `end_angle`. One angle alone is refused
  (400). An inner radius of 0 makes a disk or a pie slice; an inner radius
  not below the outer is `invalid_shape`.
- A **polygon** lists its points in order around it, either way round; the
  last joins the first. Fewer than three points are refused (400); edges
  that cross, or no area, are `invalid_shape`. In the GUI, *Edit as text*
  takes the points pasted as lines of `x, z` (or tab-separated columns from
  a spreadsheet, or a JSON array of `[x, z]` pairs), and *Copy points*
  gives them back the same way.
- `enabled` is true when absent. A **disabled** object stays in the project
  but not in the model: it does not count for the extent, and solvers never
  see it. Use it to try a variant without deleting anything; to keep
  several variants side by side, let setups
  [leave objects out](setups.md#leaving-entities-out) instead.
- The material must exist (400 otherwise). Deleting a material an object
  uses is refused.
- Gaps between objects are filled with the domain's background material.

## Overlapping objects

Objects may overlap. Where they do, the one later in the tree's order
wins, as in graphics editors: the list's last entry is in front. A hole is
an object of the background material placed after what it cuts.

- `index` gives an object's or group's place among its siblings (the
  objects and groups with the same parent), from 0. Info always carries
  it; inputs and patches may send it to move the node, before the sibling
  now at that place. Absent, or past the end, puts the node last.
- Moving a node to another `parent` without an `index` puts it last there.
- The tree is read depth first, so a group's contents stay together in
  the group's place.
- Project files keep the order as `order`, a list of `{ "object": id }` and
  `{ "group": id }`; only the order among siblings counts. A file without
  one orders objects by id, then groups.
- The model lists objects in this order, so every solver lets the last
  object containing a point decide its material.
- Any change to the tree publishes the whole geometry and all groups, as
  the indexes of siblings may move.

Solvers list the shapes they take (`shapes` in their
[capabilities](../solvers/capabilities.md)); a shape a solver does not take is
an `unsupported` issue for its setups.

Later shapes: cylinders, spheres, extrusions, Boolean combinations and
imported geometry in 3D.

## Transforms

```json
"transform": { "translate": { "x": "10", "z": "0" }, "rotate": "30",
               "scale": { "x": "2" }, "origin": { "x": "5", "z": "5" } }
```

A transform scales a shape about `origin`, rotates it about the same
point, then translates it: a point p goes to
`translate + origin + R·S·(p − origin)`. Every part is optional and
absent means none: `{}` (or no `transform`) is the identity, a missing
`origin` is (0, 0), a missing scale axis is 1.

- Lengths are constant lengths in the project's unit, `rotate` a constant
  angle in degrees, counterclockwise as everywhere; scales are constant
  and dimensionless, not 0. A negative scale mirrors.
- Points give the project's axes, as shape points do. 1D projects
  translate and scale along z, and cannot rotate (400,
  `dimension_mismatch`).
- `PATCH` replaces the whole transform; send `{}` to clear it.
- The shape's own coordinates stay as written: a box keeps its `min` and
  `max`, and the transform says where it goes.

## Groups

Groups make the geometry a tree. An object or group names the group it is
in by `parent` (absent at the top). The tree is stored flat, so every id
stays stable and scripts address any node directly.

- A group's transform applies to everything in it, after their own
  transforms, and the groups above it apply theirs in turn. The model
  gives each object one composed map (`transform` in model objects, a
  3 × 3 matrix and an offset in meters), so solvers never see the tree.
- A disabled group takes everything in it out of the model.
- A group's place in its parent's list orders everything in it against
  the group's siblings.
- Group names are unique among groups. A parent must exist, and a group
  cannot go inside itself or a group in it (400).
- Deleting a group that holds anything is refused (409, `in_use`, listing
  what it holds); move or delete its contents first. The GUI deletes the
  contents with it, as one undoable step.

**CST** keeps transforms in its history list and groups solids by
component. We store transforms on the nodes instead, so a project stays a
plain document that scripts read and write without replaying a history;
the composed maps in the model are what a history replay would give.

## Routes

`/api/projects/{id}/geometry` lists the objects (GET), creates one (POST)
or replaces them all (PUT); `/api/projects/{id}/geometry/{object_id}` reads
(GET), changes (PATCH) or deletes (DELETE) one. `/api/projects/{id}/groups`
and `/api/projects/{id}/groups/{group_id}` do the same for groups, without
replacing them all. `PATCH` with `"parent": null` moves an object or group
to the top.

## Replacing objects at once

`PUT /api/projects/{id}/geometry` replaces the whole list in one edit, giving
every object a new id. `PATCH` on one object changes only the given fields
and keeps its id.
