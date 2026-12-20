# 2D projects

Status: agreed on 2026-12-16 and built, the project model first and the
[2D FDTD](fdtd-2d.md) after it; its geometry has since grown into the
[geometry tree](geometry-tree.md).

2D extends the format that 1D, 2D and 3D share (see
[the project model](project-model.md#dimensions-one-format-for-1d-2d-and-3d)):
the x–z plane, `Point` and `Box` with active axes only, faces that grow,
ports as faces with modes, monitor regions and results on a grid. This page
covers what only 2D needs: shapes, how overlapping objects resolve, the x
faces, and what 2D does not have yet.

## What 2D is for

A 2D project is invariant along y: every object is an infinitely long
cylinder of its cross-section. That is exact for structures uniform in one
direction and a fast first look at others:

- photonics: slab waveguides, ring resonators, photonic crystals, gratings;
- time-varying and modulated structures with lateral detail: modulated
  gratings and metasurface unit cells under oblique incidence;
- scattering from long cylinders, parallel-plate and slab lines.

It also rehearses 3D: shapes, meshing, corners of absorbing boundaries,
oblique sources and field monitors on regions, at a fraction of the cost.
Quantities that would be infinite along y are per unit length in y (power
in W/m, for example); S-parameters, which are ratios, are not.

## Shapes

```
Shape
├── Box      { min, max }                               a rectangle
├── Polygon  { points: [Point] }                        at least 3 points
├── Circle   { center, radius }
├── Ellipse  { center, radii: { x, z } }
└── Ring     { center, inner_radius, outer_radius,
               start_angle?, end_angle? }               an annulus or a sector of one
```

- Lengths are constant length expressions, angles constant angle
  expressions in degrees, as everywhere.
- **Transforms** (translate, rotate, scale about a pivot) belong to
  objects and groups, not shapes; see
  [Geometry](../project/geometry.md#transforms). Angles turn
  counterclockwise as the view shows it (x to the right, z up): +x turns
  towards +z.
- **Ring angles** are measured the same way, from +x towards +z. Both are
  given or neither; without them the ring is whole. The sector runs
  counterclockwise from `start_angle` to `end_angle`; a sweep of 0° or 360°
  or more is the whole ring. `inner_radius` 0 makes a disk or a pie slice.
- Polygon points are in order around it, either way round; the last
  connects to the first. A polygon whose edges cross is an issue
  (`invalid_shape`), as are zero radii, an inner radius not below the
  outer, and zero area.
- In 1D only `Box` exists, and transforms do not rotate: other shapes and
  rotations are `dimension_mismatch`.
- Solvers list the shape types they take (`shapes` in their capabilities),
  so a solver can refuse curved shapes, for example. A solver that has
  none of a project's shapes refuses it as it refuses other unsupported
  features.

**CST** builds 2D-like structures from 3D primitives (brick, cylinder,
extruded polygon, torus) and moves them through transformations kept in
the history tree. We keep each transform on its object or group, so a
project stays a document that scripts and agents can read without
replaying a history. Booleans can come later as nodes of the same tree;
a ring is then also a circle minus a circle, but the ring shape stays,
being the common case.

*Revised on 2026-12-16:* shapes first carried their own `rotation`; it
moved into the general transform, with groups, the same day.

## Overlapping objects

The geometry tree's order decides: where objects overlap, the one later in
the list wins, as in graphics editors, where the last entry is in front.
The rule is the same in every dimension: 1D overlaps are no longer an
issue.

- A hole is an object of the background material placed after what it
  cuts.
- The list's order is also the drawing order, so what the canvas shows in
  front is what the solver sees.
- Each object and group has an `index` among its siblings; moving one
  keeps every id, so scripts stay stable.
- The tree is read depth first: a group's contents stay together.
- The model lists objects in this order, so every consumer resolves a
  point by the **last** object that contains it.

**CST** reports each overlap and asks for a boolean, except that metal
wins over other materials by itself. **Meep** lets the later object win;
**Lumerical** and **openEMS** give each object a priority (Lumerical's mesh
order, lowest winning). We take the list order, as Meep and graphics
editors do, with an `index` to move objects: one order to look at in the
list and on the canvas, rather than a number per object to keep in mind.
Asking for a boolean per overlap does not suit scripts. Metal winning by
itself, as in CST, is not built in: a metal object takes its place in the
list like any other, so nothing happens that the project does not say.

*Revised on 2026-12-16:* overlaps first resolved by an integer `priority`
per object, the later object winning among equals; the tree's order
replaced it the same day.

## Domain

- `Faces` gains `x_min` and `x_max` in 2D, for padding and boundaries; 1D
  projects keep only `z_min` and `z_max` in the file and the API.
- Periodic faces pair per axis: `x_min` with `x_max`, `z_min` with `z_max`.
- The extent is the objects' bounding box, rotated shapes and curves
  included, plus the padding on each face.

## Excitations

- **Plane waves** travel in the x–z plane: φ is 0° or 180°
  (`dimension_mismatch` otherwise), θ any angle. They enter through the
  faces they travel away from, which must be open: at an oblique angle
  both an x face and a z face. Along a periodic axis a wave enters through
  no face: the cell repeats there, and the solver applies the phase of the
  angle across it (Bloch-periodic boundaries). This is the usual setup for
  gratings and photonic crystals under oblique incidence, so it is no
  issue; a wave along periodic axes only, entering through no face, is
  (`boundary_mismatch`). CST's unit cell boundaries with a plane wave at a
  scan angle work the same way.
- **Waveguide ports** take a whole face. Polarization angles on a face are
  measured from its first tangent axis towards its second, in the order
  x → y → z → x: on z faces 0° is E along x and 90° along y, as in 1D; on
  x faces 0° is E along y and 90° along z. A port on part of a face (its
  `region`) comes with the 2D solver.

## Not in 2D yet

Lumped elements, discrete ports, current densities and field sources are
placed at a point that, in 1D, stands for a plane across the domain.
Elements, discrete ports and sources became edges in 2D, along y or, with
an `end`, in the plane ([design](fdtd-2d-elements.md)). Current densities
and field sources in a 2D project are still a `dimension_mismatch`
issue. The material map, which samples the 1D
geometry strip's colors, is 1D only as well.

## Decisions

Agreed on 2026-12-16:

- 2D is worth having for photonics and modulated structures, and as a
  rehearsal for 3D.
- Overlaps resolve by the geometry tree's order, the last entry in front,
  in every dimension (first by an integer `priority`, replaced the same
  day).
- 2D shapes: box, polygon, circle, ellipse and ring (with sectors).
- Objects and groups carry a transform: translate, rotate and scale about
  a pivot, in every dimension (1D without rotation). Groups are stored
  flat with parent ids; the order among siblings is kept apart.
- 2D and later 3D projects edit on a canvas between each section's list
  and form, with gizmos to move, rotate and scale.
- Elements and discrete ports wait for the 2D solver.
