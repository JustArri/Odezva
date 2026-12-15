# Geometry

The geometry is a list of objects (`geometry` in projects and models). An
object is a shape made of a material.

```
Object { name, material, shape, enabled? }

shape
└── box { min, max }     corners as points; in 1D, a segment of the z axis
```

```json
{ "name": "slab", "material": 2,
  "shape": { "type": "box", "min": { "z": "30" }, "max": { "z": "30 + d" } } }
```

- Points give a coordinate for each axis of the project's dimension and no
  other: `{ "z": … }` in 1D (see [Domain](domain.md#axes)). A missing or
  extra coordinate is refused (400), as in "min gives x, which 1D projects
  do not have".
- Coordinates are constant lengths; on every axis `min` must be below `max`
  (otherwise `invalid_interval`). Issues name them `min.z`, `max.z`.
- `enabled` is true when absent. A **disabled** object stays in the project
  but not in the model: it does not count for overlaps or the extent, and
  solvers never see it. Use it to try a variant without deleting anything.
- The material must exist (400 otherwise). Deleting a material an object
  uses is refused.
- **Overlapping objects** are an `overlap` issue. The GUI lets you slide an
  object over others so you can rearrange the geometry, but the project
  cannot run until no two objects overlap.
- Gaps between objects are filled with the domain's background material.

Later shapes: polygons and circles in 2D; cylinders, spheres, extrusions,
Boolean combinations and imported geometry in 3D. A box covers rectangles
and bricks. Boolean shapes and groups will be how objects combine.

## Routes

`/api/projects/{id}/geometry` lists the objects (GET), creates one (POST)
or replaces them all (PUT); `/api/projects/{id}/geometry/{object_id}` reads
(GET), changes (PATCH) or deletes (DELETE) one.

## Replacing objects at once

`PUT /api/projects/{id}/geometry` replaces the whole list in one edit, giving
every object a new id. `PATCH` on one object changes only the given fields
and keeps its id.
