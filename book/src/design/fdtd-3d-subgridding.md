# Subgridding in the 3D FDTD

Status: proposed on 2026-12-21 at the user's request ("let's start with
recommendations from yesterday"), following the verdict of the
[FIT experiment](fit-subgridding.md): subgridded blocks inside the 3D
FDTD, each a structured stencil, coupled at the box faces by the
experiment's constrained interpolation; local time steps later. Phase 1
is built: see [phase 1 as built](#phase-1-as-built).

## Why

A rectilinear mesh runs every line through the whole domain. The lines
a small model needs then fill whole slabs of the domain with fine
cells. On the RFID tag of the optimization study (the fast and the slow
point of its 18):

| | fast point | slow point |
|---|---|---|
| cells | 427 k | 442 k |
| fine along all three axes (the tag's box) | 20 k (5 %) | 25 k (6 %) |
| fine along one or two axes only (slabs) | 323 k (76 %) | 341 k (77 %) |
| fine box alone, plus the domain in coarse cells | about 86 k | about 94 k |

("Fine" is a cell below a quarter of the largest; the tag's fine box is
about 98 × 13 × 10 mm of a 407 × 342 × 318 mm domain with its PML.)

A fine box inside a coarse grid would need about 5 times fewer cells.
The time step stays the fine cells' until phase 4. On the GPU, whose
dispatches cost about 5 µs each on WSL whatever their size, the step
would gain about 2 times on this tag; larger models gain more. Mesh
settings alone do not get there: what changes the results least (fewer
PML cells, coarser cells far from the model, fewer cells per
wavelength) gains about 1.4 times, and what gains more moves the tag's
resonance by 4 to 20 MHz.

## The scheme

The [FIT experiment](fit-subgridding.md#the-system) wrote the grid as
edge voltages e and face fluxes b, with a curl C of ±1 and diagonal
masses:

```text
b⁺ = b − Δt C e
M_ε e⁺ = M_ε e + Δt (Cᵀ M_ν b⁺ − i)
```

On one Yee grid this is the 3D FDTD itself: e is E times its edge's
length, b is μH times its face's area, and the masses are the
coefficients the FDTD already uses. A fine box adds:

- **Hanging edges.** A fine E edge on the box's surface is no unknown of
  its own: it is interpolated from the coarse E edges of the surface,
  constant along a coarse edge and linear across it, e_fine = P e_coarse.
  Its mass is lumped onto the coarse edges it reads.
- **Covered cells.** Coarse cells inside the box hold no fields: their
  E and H are left out.
- **Surface faces.** A fine face lying in the box's surface (H normal to
  the surface) takes half its fine cell and its share of the coarse cell
  outside; the coarse face it lies in is left out.
- **The transpose.** A coarse E edge of the surface is updated with
  Cᵀ M_ν b over the faces around it: the coarse ones outside, and the
  fine ones whose circulation reads it through P, weighted by P.

With M_ε and M_ν diagonal and positive the coupled system keeps the
form above, so the leapfrog conserves a discrete energy and is stable
below Δt = 2/√λ_max, as the experiment showed for nesting of any depth.
The fine cells' Courant limit bounds λ_max from below; phase 1 measures
how far the hanging edges lower it (a power iteration over the coupled
update finds it, as the experiment's `System::time_step` does).

### On structured grids

The two grids stay structured, each stepped by the FDTD's own row loops
(and on the GPU, phase 3, by its kernels). Only the surface takes rows
of its own, a few per cent of the points:

1. Step H on both grids. Coarse H inside the box and on its surface is
   left out of the coarse update; fine H on the surface takes its
   surface mass.
2. Step E on both grids. Coarse E on the surface takes its own update,
   from the coarse H outside and the fine H inside through Pᵀ, with its
   lumped mass. Coarse E inside the box is held at 0.
3. Interpolate the fine surface E from the coarse surface E (P).

These are the same kind of sparse lists the solver keeps for plane
waves' corrections and conductors' walls.

### What goes where

The fine box holds the model: every object, port, element, source,
probe and monitor lies inside it, at least a margin of coarse cells
from its surface, so the surface runs through background material only.
Outside are the background, the padding, the PML, open or periodic
faces, plane waves' boxes and far-field boxes. So the fine box is the
solver as it is, with every feature, and the coarse grid needs only
the background, PML and the boundaries.

Waveguide ports on the domain's faces need the fine box to reach the
face. That is left for later: a project whose ports lie on its faces is
not subgridded.

### Choosing the box

The mesher meshes as now. The box is where the lines are finer than the
coarse cells: per axis, the span of cells below the largest near the
model over `ratio`, widened by a margin. Inside it the fine lines stay;
they are grouped by `ratio` into the coarse lines, so each coarse line
inside the box is a fine line too. Outside it the coarse lines grade up
from the grouped size to the far cells, as the mesher grades now. A
setting turns subgridding on (`subgrid`, off at first) and sets the ratio
(3, odd so that a coarse edge's middle is a fine node).

## Phases

1. **The coupling on the CPU, in vacuum and dielectrics.** A fine box in
   a coarse grid with PEC walls, both stepped by the FDTD's row loops,
   the surface by its own lists. Tests: the energy stays constant to
   rounding over long runs; a cavity's modes match a fully fine grid's;
   a dielectric block inside the box scatters as on a fully fine grid.
   Measure the time step the coupling allows. A loaded cavity's
   resonance stands in for the scattering test.
2. **In the solver.** The box chosen from the mesh, the model's features
   on the fine grid, PML, padding and the boundaries on the coarse grid;
   recording reads each probe and monitor from the grid it lies in. The
   RFID tag against its fully fine run.
3. **On the GPU.** Both grids in the kernels, the surface's lists as
   kernels of their own.
4. **Local time steps.** The coarse grid steps every `ratio` fine steps,
   with a coupling stable by construction (the experiment's trials found
   plain LTS-LF unstable in narrow bands).

## Phase 1 as built

`fdtd_3d::subgrid` holds two structured grids of the integral form (edge
voltages and face fluxes in flat arrays over nodes, masses per edge and
face), a fine box in a coarse one, with the coupling above: the hanging
edges and the coarse surface's update are one list, read both ways. It
steps its grids by loops of its own rather than the solver's `Fields`,
which phase 2 brings in. Tests, in a 24 × 16 × 8 mm metal cavity of
1 mm cells with a box of 8 × 6 × 4 cells refined by 3:

| | result |
|---|---|
| energy over 20 000 steps | the mean of the last 2 000 within 2·10⁻⁵ of the first 2 000's |
| stable time step, coupled | 0.653 ps, 1.017 times the fine grid's own Courant limit |
| empty cavity, TM₁₁₀ (exact 11.2596 GHz) | box by 1: 11.2524 GHz (the coarse grid's own); by 3: 11.2439 GHz |
| εr 4 block inside the box, lowest mode | fully fine 11.0907 GHz, fully coarse 10.9430, subgridded 11.0760 |

So the coupling keeps its energy, costs the time step nothing (the
hanging edges' lumped masses keep the coarse surface edges' limit above
the fine cells'), and brings a block's resonance within 10 % of the
fine grid's from the coarse grid's error. The empty cavity moves by
0.08 %: the interface's interpolation is first order, the price of
energy conservation, as the FIT experiment found.

## Choices

- **Structured blocks over a sparse system**: the experiment's sparse
  stepping took 20 to 40 ns per cell on one thread against the stencil's
  15, and the stencil runs on the GPU.
- **One fine box per model**, chosen automatically: a tag, a board or an
  antenna is one compact region. Several boxes, and boxes in boxes, can
  come when projects need them.
- **The model inside the box**, so that every feature runs unchanged on
  the fine grid, rather than teaching each feature to cross the surface.

## Elsewhere

- **CST**'s transient (FIT) solver has a multilevel subgridding scheme
  in recent versions; its TLM solver lumps cells into an octree away
  from the model's features, 2:1 to 5:1 between neighbors.
- **openEMS** and **Lumerical FDTD** run lines through the domain;
  Lumerical's mesh-override regions refine slabs too.
- **HFSS**'s transient solver steps tetrahedra (discontinuous Galerkin)
  with local time steps per element size.
