# Geometry

The geometry is a list of objects (`geometry` in projects and models). An
object is a shape made of a material.

```
Object { name, material, shape, enabled?, priority? }

shape
├── box      { min, max, rotation? }             1D: a segment of z; 2D: a rectangle
├── polygon  { points: [Point], rotation? }      2D, at least 3 points
├── circle   { center, radius }                  2D
├── ellipse  { center, radii: { x, z }, rotation? }               2D
└── ring     { center, inner_radius, outer_radius,
               start_angle?, end_angle? }        2D: an annulus, or a sector of one
```

```json
{ "name": "slab", "material": 2,
  "shape": { "type": "box", "min": { "z": "30" }, "max": { "z": "30 + d" } } }
```

```json
{ "name": "bend", "material": 3, "priority": 1,
  "shape": { "type": "ring", "center": { "x": "32", "z": "6" },
             "inner_radius": "4", "outer_radius": "6",
             "start_angle": "0", "end_angle": "120" } }
```

- Points give a coordinate for each axis of the project's dimension and no
  other: `{ "z": … }` in 1D, `{ "x": …, "z": … }` in 2D (see
  [Domain](domain.md#axes)). A missing or extra coordinate is refused
  (400), as in "min gives x, which 1D projects do not have".
- 1D has boxes only, without rotation; other shapes are refused (400,
  `dimension_mismatch`).
- Lengths are constant lengths; angles constant angles in degrees. On every
  axis a box's `min` must be below its `max` (otherwise `invalid_interval`).
  Issues name fields by their path: `min.z`, `center.x`, `points[2].z`,
  `radii.x`.
- **Angles** turn +x towards +z: counterclockwise in the GUI, which draws x
  to the right and z up. `rotation` turns a shape about its center: a box's
  middle, a polygon's centroid, an ellipse's center.
- A **ring** is whole without angles; with both it is the sector from
  `start_angle` counterclockwise to `end_angle`. One angle alone is refused
  (400). An inner radius of 0 makes a disk or a pie slice; an inner radius
  not below the outer is `invalid_shape`.
- A **polygon** lists its points in order around it, either way round; the
  last joins the first. Fewer than three points are refused (400); edges
  that cross, or no area, are `invalid_shape`.
- `enabled` is true when absent. A **disabled** object stays in the project
  but not in the model: it does not count for the extent, and solvers never
  see it. Use it to try a variant without deleting anything.
- The material must exist (400 otherwise). Deleting a material an object
  uses is refused.
- Gaps between objects are filled with the domain's background material.

## Overlapping objects

Objects may overlap. Where they do, the higher `priority` wins (an integer,
0 when absent), and among equal priorities the later object (the higher
id). A hole is an object of the background material with a higher priority
than what it cuts. The model lists objects from the lowest priority to the
highest, so every solver lets the last object containing a point decide
its material.

Solvers list the shapes they take (`shapes` in their
[capabilities](../solvers/capabilities.md)); a shape a solver does not take is
an `unsupported` issue for its setups.

Later shapes: cylinders, spheres, extrusions, Boolean combinations and
imported geometry in 3D. Boolean shapes and groups will be how objects
combine.

## Routes

`/api/projects/{id}/geometry` lists the objects (GET), creates one (POST)
or replaces them all (PUT); `/api/projects/{id}/geometry/{object_id}` reads
(GET), changes (PATCH) or deletes (DELETE) one.

## Replacing objects at once

`PUT /api/projects/{id}/geometry` replaces the whole list in one edit, giving
every object a new id. `PATCH` on one object changes only the given fields
and keeps its id.
