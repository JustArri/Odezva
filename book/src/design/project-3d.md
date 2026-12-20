# 3D projects

Status: proposed on 2026-12-17, designed and started autonomously at the
user's request ("start the 3D FDTD: design the 3D project model and 3D
FDTD, then build phase 1"); to review. Built on 2026-12-17, and grown
since into the [geometry tree](geometry-tree.md). The [3D FDTD](fdtd-3d.md)
and [its GPU version](fdtd-3d.md#on-a-gpu) solve it.

3D completes the format that 1D, 2D and 3D share (see
[the project model](project-model.md#dimensions-one-format-for-1d-2d-and-3d)):
the axes x, y and z, all six faces, points with all three coordinates.
Like [2D](project-2d.md), it adds values to the format, not new forms of
it: everything a 2D project says reads the same in 3D with y added.

## Shapes

```
Shape (3D)
├── Box        { min, max }                         axis-aligned
├── Sphere     { center, radius }
├── Ellipsoid  { center, radii: { x, y, z } }
├── Cylinder   { start, end, radius, inner_radius? }  a rod or tube between two points
└── Extrusion  { axis, from, to, profile }           a 2D shape swept along x, y or z
```

- **Cylinder** runs from `start` to `end` along any direction, so a
  slanted via or a rod at an angle needs no rotation. With an
  `inner_radius` it is a tube; coaxial lines are two tubes and a rod.
- **Extrusion** sweeps a 2D shape (box, polygon, circle, ellipse or ring)
  along `axis` from `from` to `to`. Its profile is written in the plane's
  two other axes in x, y, z order, its angles turning the first towards
  the second: along z a profile has x and y, along x it has y and z,
  along y it has x and z, as a 2D shape does. Printed circuits,
  microstrip lines, patches, photonic-crystal slabs and ring resonators
  are extrusions; so is any 2D project's object, along y.
- Every constraint of 2D shapes holds for profiles; a sphere's radius,
  an ellipsoid's radii and a cylinder's radius are positive, an inner
  radius below the outer, `start` and `end` apart.
- 2D shapes on their own are a `dimension_mismatch` in 3D, and 3D shapes
  in 1D and 2D.
- **Later:** cones and frustums (tapers, horns), tori, bodies of
  revolution, booleans as nodes of the geometry tree, and imported
  meshes (STL, STEP). They join `shapes` in the capabilities like the
  others. Proposed in the [geometry tree](geometry-tree.md).

**CST** offers brick, sphere, cylinder, cone, torus, extrusions and
rotations of profiles, and booleans in its history. **Meep** has block,
sphere, cylinder (with a cone variant), ellipsoid and prism (an
extruded polygon). **openEMS** has box, sphere, cylinder, cylindrical
shell, polygon extrusions and rotations, and imported STL. Ours is the
common set; cones come next.

## Transforms

Objects and groups keep their transform (translate, rotate, scale about
a pivot). In 3D a rotation turns about an axis: `rotate` is the angle and
`axis` (x, y or z) the axis through the pivot, y when absent, so a 2D
transform reads the same in 3D. Rotations about other axes nest: a group
rotates what it holds. About y a rotation turns +x towards +z, as in 2D;
about z it turns +x towards +y, about x +y towards +z.

## Overlaps

As in every dimension: the later object in the geometry tree wins.

## Domain

- `Faces` gains `y_min` and `y_max` in 3D.
- Periodic faces pair per axis.
- The extent is the objects' bounding box plus the padding on each face.

## Excitations

- **Plane waves** travel in any direction (θ, φ) with any polarization ψ.
  They enter through every face they travel away from, which must be
  open, unless that axis is periodic (then Bloch-periodic, as in 2D).
- **Waveguide ports** take a face or a region of one, with modes from a
  2D mode solver over the port's cross-section (phase 3 of the solver).
- **Elements, discrete ports and sources** are edges, as in 2D; current
  densities and field sources stay 1D.

## Outputs

- **Probes** at points.
- **Monitors** on a region: a box, flat along one axis for a plane (the
  usual case: a cut through a structure), or a volume. Results are on
  the grid's points of the region, with `x`, `y` and `z` arrays; a time
  monitor's frames are `[time, x, y, z]`. A volume's frames grow fast, so
  the model warns when a time monitor's frames would exceed 1 GB.
- Port signals, S-parameters, the energy balance and cross sections come
  with the solver's phases.

## In the GUI

3D projects edit on a **perspective view** of the whole structure,
drawn with three.js (the user agreed to the package on 2026-12-17), in the
place the 2D canvas takes. It draws the solids in their material colors
where their transforms put them, the domain with its padding (dashed),
electric, magnetic and periodic faces as tinted planes, and the axes at
the domain's corner. Drag turns the view, right-drag pans, the wheel
zooms; a click on a solid selects it in the geometry section, and the
selected one is outlined. The selected plane wave shows as arrows for its
travel and its E, a waveguide port as its face, a probe as a dot and a
monitor as its region's box. *See through* draws the solids translucent,
for what lies inside others.

Forms edit 3D shapes and transforms (x, y and z, and the rotation's
axis); there is no dragging in 3D yet. **Three cuts** through the domain
(x–y, x–z and y–z), each the 2D canvas with a slider along the third
axis, would add drag editing; they wait until wanted. Results of plane
monitors show in the 2D field view, a volume's as a cut along a chosen
axis.

## Decisions

Proposed on 2026-12-17, to review:

- 3D shapes: box, sphere, ellipsoid, cylinder (two points, optional inner
  radius) and extrusion of any 2D shape; cones next.
- A rotation in 3D turns about x, y or z through the pivot; y by default.
- The GUI shows 3D projects in a three.js perspective view and edits them
  in forms; cuts with the 2D canvas, for dragging, come later.
