# Surface currents

Status: built (2026-12-18), with surface charge: the results, the 3D
and 2D FDTD on the CPU and the GPU, the `.vtp` export, the monitor form
and the GUI's view. Item 10 of
[3D field views](field-views-3d.md).

A **surface current** monitor records the current on conductors'
surfaces, J_s = n × H in A/m, and a **surface charge** monitor the charge
on them, ρ_s = n · D in C/m². On a patch antenna, a filter or a
connector, they show where the current runs, which no cut through the
volume shows well: the current lives on the metal, a fraction of a cell
thick.

## What others do

- **CST** has an "H-field and surface current" monitor, and shows the
  surface current on perfect and lossy metal solids, computed from H at
  their surfaces. How it samples H is not in the sources found, so this
  design does not follow it.
- **HFSS** plots `Jsurf` (magnitude, complex magnitude, vector) on the
  conductors' faces, as n × H, the fields inside a conductor taken as
  zero; on lossy metal, the same n × H, the whole current in the skin.
- **Tidy3D** has a surface field monitor on perfect and lossy metal
  that stores the tangential H and the normal E, from which the current
  and the charge follow.
- **openEMS** has none: its dumps are boxes and planes, and its current
  density dump is curl H through the volume.

Users of CST ask why a wire's surface current times its circumference
does not give the current a current monitor shows. Here it does, to the
mesh's accuracy, and the tests check it.

## The results

Both are monitors of a new kind of place: a **surface**, a mesh of
triangles over the conductors' faces, rather than a grid through the
volume.

- `MonitorField::SurfaceCurrent`, A/m, a vector: a `FieldSnapshot` at a
  frequency, a `FieldSeries` over time, as E and H are.
- `MonitorField::SurfaceCharge`, C/m², a scalar: a `ScalarSnapshot` or a
  `ScalarSeries`. Both are linear in the fields, so a combination of runs
  sums them.

Their grid is a new variant of the results' `Grid`:

```text
Grid::Surface {
    vertices,   // [vertices, 3], m           dataset grid.vertices
    cells,      // [cells, 3], vertex indices  dataset grid.cells
    normals,    // [cells, 3], unit, out of the conductor   grid.normals
    areas,      // [cells], m²                 dataset grid.areas
    materials,  // [cells], the conductor's material id     grid.materials
}
```

Values are per cell, a triangle's value at its centroid: what a method
of moments gives natively (one value per triangle), what a finite
element solver can give, and what VTK calls cell data. `cells` has 3
columns in 3D; in 2D (below) it has 2, segments of the outlines. A
region keeps the cells whose centroid lies in it.

The mesh is the solver's: nothing ties it to the GUI's drawing of the
solids, and another solver may give another. A script integrates the
current over a cut by the areas and normals alone.

Which conductors: perfect conductors and lossy metals, the two kinds of
material that have walls. A normal material with a high σ carries a
volume current, which the current density monitor shows.

## How the 3D FDTD records them

### The surface

The solver lays triangles over every solid's faces, about as long as the
local cell is across them, from its shape: a box's faces as grids of squares, an
ellipsoid by latitude and longitude, a cylinder's mantle and caps, an
extrusion's profile edges along its axis and its profile as caps. The
object's transform maps the vertices; normals follow from the mapped
triangles. The tessellation lives in `odezva-core`'s shapes, beside
containment, so any solver can use it.

A triangle is a conductor's surface when the materials just either side
of its centroid, as the objects' order resolves them, are a conductor on
one side and not on the other. Its normal then points out of the
conductor. Each surface is taken once:

- a conductor's own faces count where the conductor wins inside them;
- another object's faces count where a conductor borders them without
  a face of its own there, as a vacuum box inside a metal block, whose
  faces are a waveguide's walls;
- where a conductor and another object share a face, only the
  conductor's counts;
- two conductors that touch carry no surface between them.

A **thin sheet**, metal thinner than a cell, keeps both faces, each
seeing its own side: the current on the top and on the bottom of a
patch, which add up to the patch's current.

### The values

At each triangle's centroid p with normal n, the solver samples H at
p + d n, d being half the local step along n (Σ |nᵢ| Δᵢ / 2), so that on a
surface along grid lines it reads the H nodes half a cell out, where Yee
puts them. Each component is trilinear over its own lattice, with H
points whose face the walls close whole left out and the rest
reweighted; the same for D (ε E) for the charge. Then J_s = n × H and
ρ_s = n · D.

Inside a lossy metal the grid holds no field, so the same n × H is the
whole current in the skin per unit width, as HFSS defines it.

Half a cell out, H around a wire of radius a has fallen by a / (a + d):
17 % for a wire 2.4 cells in radius, which the coax test showed. So each
facet carries its **shape operator** S, how its normal turns along it,
and the sample is carried back to the surface: with no current or
charge just outside a conductor and H's normal part 0 on it, the
tangential H at the surface is (I + d S) H at d, and the normal D is
(1 + d tr S) D_n, to first order and exactly for a wire or a bore. It is
a fixed matrix per facet, so the values stay linear. Extrapolating from
samples at d and 2d, the other option, left 5 % on that wire. On a flat
surface along grid lines, H is read where it lives and S is 0.

A plane wave's total-field box: outside it the grid holds the scattered
field, so samples there add the incident one, as the volume monitors'
do.

### Recording, GPU and size

The surface is a tap like a monitor's region: the recording asks the
solver for the triangles' H (or E) reads and their weights, and the
monitor transforms or stores the values per frame as any other. The GPU
solver reads taps by index lists already, so it records surfaces with
no kernel of its own. A time monitor records three components per
triangle and frame; recordings are compressed and go to disk as they
run, so a patch's ten thousand triangles over a few hundred frames are
small.

## In 2D

The surface is the conductors' outlines, uniform along y: segments
about a cell long, each with its normal in the x–z plane. J_s = n × H
has its y component from H's in-plane components (TE) and its in-plane
component from H_y (TM); the 2D solver holds both polarizations, so both
show. Values are per unit length along y, as every 2D result is.

Each piece carries the outline's curvature κ, so the sample is carried
back as in 3D, S being κ t tᵀ along the piece's tangent t. Next to a
conformal wall with E along y the 2D grid's field was off until nodes
the wall passes near were held at 0
([pitfall](pitfalls.md#surface-current-beside-a-2d-conformal-wall)).
The view draws each piece as a thin prism, a tenth of the structure deep
along y and a fiftieth wide out of the metal, so that it shows when
looking along y and from the side.

## In the GUI

A surface result opens in the 3D view (2D projects too, the outlines
extruded a little along y) with the structure drawn as now and the
conductors' surfaces colored by the value:

- |J_s| by default, or a component, the real or imaginary part, peak
  and RMS, on the field views' color scales, dB included;
- the phase player and a time monitor's player as for fields: the
  surface's colors follow;
- **arrows** on the surface, as on the planes: one per patch of about
  the density chosen, along Re(J_s e^{jφ}), so the current is seen to
  flow;
- the value under the pointer, with the triangle's position and normal.

The downloads have a `.vtp` (VTK polydata) beside the arrays, with the
triangles and their values as cell data, for ParaView.

## Where we differ

- **One surface per conductor face, from the geometry.** Thin sheets
  show both faces, and a guide's inner walls show though no conductor
  object has faces there.
- **The current adds up.** The tests integrate J_s around a wire and
  across a strip and compare with the current a path of H gives.
- **Charge too**, which CST's time-domain monitors do not offer.

## Tests

- A perfectly conducting plate under a normally incident plane wave
  carries J_s = 2 n × H_inc on the lit side and nothing on the shadowed
  side, within 2 %; a thin sheet (a tenth of a cell) the same on its two
  faces.
- A coaxial line driven by its port: J_s around the inner conductor,
  integrated over its circumference, gives the line's current from the
  port's wave within 2 %, and the outer conductor's inner wall the
  opposite.
- A lossy plate: J_s matches the plate's H, and the power the surface
  impedance takes from it, Re(Z_s) |J_s|² / 2 over the area, matches the
  energy balance's metal loss within 2 %.
- Charge: on the coax's inner conductor, ρ_s integrated around it gives
  the line's charge per length, C′ V, within 2 %.
- Each surface taken once: a metal block with a vacuum box inside, and a
  metal box touching a dielectric one, give the expected faces and area.
- The GPU solver gives the CPU's values within single precision.

## Phases

1. **3D, the results and the FDTD.** The surface grid, the two monitor
   quantities, the tessellation and the conductors' faces in
   `odezva-core`, the FDTD tap (CPU and GPU), the arrays and the `.vtp`,
   the editor's monitor form, and the solver's capabilities. Tests as
   above.
2. **The GUI view**: the surface in the 3D view, colors, player, arrows,
   readout.
3. **2D**: outlines as segments, in the 2D FDTD and the same view.

## Decided

- Surface charge came in phase 1.
- Triangles are about a cell across, the smallest of an object's mean
  cells along x, y and z; no setting yet. An object past 400 000
  triangles gets larger ones.

## Built

The tessellation is `odezva-core`'s `facets` (each facet's corners, its
point on the true surface, normal and shape operator); the 3D FDTD's
`surfaces` picks the conductors' faces, and its sampling the surface tap.
In 2D, `facets` also gives a plane outline's boundary as pieces with
their curvature, and the 2D FDTD's `surfaces` and sampling do the same.
The tests are in [the 3D FDTD](../solvers/fdtd-3d.md#surface-currents)
and [the 2D FDTD](../solvers/fdtd-2d.md#surface-currents):
the coax's current and charge agree within 0.1 %, its two conductors
within 3 % at 40 cells per wavelength, the mesh's first-order error.
