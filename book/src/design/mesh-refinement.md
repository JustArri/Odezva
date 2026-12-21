# Mesh refinement

Status: proposed on 2026-12-20; the user chose the recommendations
below, to be built in the order of the proposal. Phase 1 (global
settings) and phase 2's format and 3D mesher (mesh rules) built on
2026-12-20; per CST, a rule's volume step applies over each selected
part's box, not over the selection's union. Phase 2's GUI form and phase
3 (adaptive passes, [Mesh passes](../jobs.md#mesh-passes)) built on
2026-12-21: a job of its own whose passes raise the settings by a factor
until the largest |ΔS| from the pass before is within a tolerance, each
pass's settings written into the setup from the job's details. Phase 4
(the optimization mesh) built on 2026-12-21 for the 2D and 3D FDTD:
`fixed_mesh` on an optimization, its points meshed through the start's
lines ([Keeping the mesh fixed](../project/sweeps-optimizations.md#keeping-the-mesh-fixed)).

The rectilinear meshers size cells by the wavelength in each material,
put lines at objects' boxes and, since 2026-12-20, refine across curved
solids (`cells_per_radius`). A user cannot yet ask for finer cells where
they know the fields change fast, such as a metal edge, a feed gap or one
part of a board, nor coarser ones where they do not. CST Studio Suite's
hexahedral mesher is the reference (its 2024 help).

## What CST offers

Global settings (Mesh Properties, Hexahedral):

- **Maximum cell**, by cells per wavelength, cells per largest model-box
  edge, or an absolute size, **separately near the model** (inside its
  bounding box) and **far from it**.
- **Minimum cell**, as a fraction of the maximum cell near the model or
  absolute per axis. It stops thin parts and gaps from over-refining,
  since the smallest cell sets the time step.
- **Refine:** additional fine cells around the model box; **equilibrate
  ratio** (neighboring cells differ by at most this); material-based
  refinement on or off; **edge refinement** around edges, by the minimum
  cell, a fraction of the maximum cell, or an absolute step, with
  additional cells around each edge, optionally for PEC and lossy-metal
  edges only.
- **Snapping:** which features mesh lines snap to: axial edges, planes,
  elliptic edges, spheres, cylinders, cylinder and ellipse centers, tori.

Local mesh properties, per solid, wire or mesh group (a group's
settings apply to its members):

- **Consider for simulation** (off: the object shapes the mesh but is not
  simulated) and **consider for bounding box**.
- **Volume refinement** over the object's box plus a buffer of 3 cells:
  an absolute step, a fraction of the maximum cell, or a number of cells
  across the object, the same or separate per axis.
- **Edge refinement** of its own, combined with the global one by taking
  the smaller step.
- **Snapping** per axis and per feature, or the global settings.
- **Use global refinement settings** off ignores the global ones for it.

Adaptive refinement (transient solver): passes that each refine and
rerun, until the S-parameters (or a 0D result) change by less than a
delta for some passes in a row, between a minimum and a maximum number
of passes. Two strategies: **energy based** (refine where the field
energy was dense, cells growing by a factor per pass, per axis) and
**expert-system based** (raise lines per wavelength and the lower mesh
limit each pass; the settings found are kept for later sweeps and
optimizations without adapting again).

The optimizer's mesh setting, **Move mesh on parameter change**, morphs
the existing (tetrahedral) mesh to the changed geometry, not remeshing,
so that points do not differ by mesh noise. A rectilinear mesh has no
such morph; its counterpart is keeping the mesh lines that do not depend
on what changed.

## What Odezva has

| CST | Odezva (3D FDTD) |
|---|---|
| Cells per wavelength | `cells_per_wavelength`, per material box |
| Minimum cell, absolute | `min_cell_size` |
| Equilibrate ratio | `max_grading` |
| Snapping to boxes and planes | breakpoints at every object's (and operand's) box |
| Curved-feature refinement | `cells_per_radius` |
| Thin parts and gaps | the subgridding mesher's features (FIT); not the FDTD's |
| Subpixel material averaging | `subpixel` |

Missing: near/far maximum cells, a relative minimum cell, edge
refinement, local (per-object) refinement and exclusion, adaptive passes.

## Proposal

1. **Global settings**, flat in the setup as now: `max_cell_far` (a
   factor on the cell outside the model box, default 1), `min_cell`
   relative (`min_cell_fraction` of the largest cell near the model,
   beside the absolute `min_cell_size`), and **edge refinement**
   (`edge_cells`: cells across a band around each metal edge, by a step
   = the wavelength cell / `edge_refinement`; 0 off). Metal edges are
   those of PEC and conductor objects and sheets: where currents crowd
   and the field is singular.
2. **Local rules**, a list in the setup: `mesh_rules`, each selecting
   geometry nodes by id or by tag (the tags' selection), with a volume
   step (absolute, fraction, or cells across, per axis or all), an
   optional edge step, a buffer of cells around, and `ignore` (no
   breakpoints from it, for a part that should not shape the mesh).
   Rules live in the setup, not on the nodes, so the project stays
   solver-agnostic and two setups can mesh the same geometry
   differently, as a coarse and a verify setup do.
3. **Adaptive passes**, a job kind like a sweep: reruns the setup with
   `cells_per_wavelength` (and the curve and edge refinement) raised by
   a factor per pass until the S-parameters change by less than a delta
   for a number of passes, between a minimum and a maximum. It reports
   each pass and the settings it ended on, which the user can write back
   into the setup (CST's expert-system strategy). Energy-based
   refinement needs an energy-density monitor and a mesher that takes a
   density; later.
4. **Optimization mesh**: an option to keep the start point's mesh lines
   fixed for every point, adding only the breakpoints of what the point
   moves, so points differ by geometry, not mesh noise; a point's verify
   run (fine setup) is unaffected.

The GUI: the setup form groups mesh settings as now; a Mesh rules list
under it, each rule a selection (nodes or tags) and its steps; the mesh
view colors refined regions' lines.

## Decisions

1. Global settings as proposed, as `max_cell_far` (default 1),
   `min_cell_fraction` (0, off) and `edge_refinement` (0, off, as CST
   for new models) with `edge_cells` (3). Metal edges are refined per
   axis around the faces of conductors, sheets and wires, which a
   rectilinear mesh cannot tell from their edges.
2. Local rules in the setup, by node id or tag.
3. Adaptive passes after 1 and 2, by raising the settings each pass
   until the S-parameters settle; energy-based refinement later.
4. A fixed mesh during an optimization, off by default.
