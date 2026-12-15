# Objects

An object is a shape made of a material.

```
Object { name, material, shape }

shape
└── interval { start, end }     1D: a segment of the z axis
```

```json
{ "name": "slab", "material": 2, "shape": { "type": "interval", "start": "30", "end": "30 + d" } }
```

- `start` and `end` are constant lengths; `start` must be below `end`
  (otherwise `invalid_interval`).
- The material must exist (400 otherwise). Deleting a material an object
  uses is refused.
- **Overlapping objects** are an `overlap` issue. The GUI lets you slide an
  object over others so you can rearrange the geometry, but the project
  cannot run until no two objects overlap.
- Gaps between objects are filled with the domain's background material.
- A shape must match the project's dimension (`dimension_mismatch`
  otherwise).

Later shapes: rectangles, polygons and circles in 2D; bricks, cylinders,
spheres, extrusions, Boolean combinations and imported geometry in 3D.
Boolean shapes will be how objects combine.

## Replacing objects at once

`PUT /api/projects/{id}/objects` replaces the whole list in one edit, giving
every object a new id. `PATCH` on one object changes only the given fields
and keeps its id.
