# Subgridding in the 3D FDTD

Status: proposed on 2026-12-21 at the user's request ("let's start with
recommendations from yesterday"), following the verdict of the
[FIT experiment](fit-subgridding.md): subgridded blocks inside the 3D
FDTD, each a structured stencil, coupled at the box faces by the
experiment's constrained interpolation; local time steps later. Phases
1 to 3 are built: see [phase 1](#phase-1-as-built),
[phase 2](#phase-2-as-built) and [phase 3 as built](#phase-3-as-built).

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

## Phase 2 as built

The CPU solver subgrids when `subgrid_ratio` is above 1
([solver](../solvers/fdtd-3d.md#subgridding)). Where it differs from
the plan above:

- **The fine box is the solver's own grid.** The problem's `Space` is
  the box, meshed with the model's lines and held at E = 0 on its faces
  like electric walls, so every feature (conformal walls, sheets, wires,
  elements, discrete ports, probes, monitors) runs on it unchanged. The
  coarse grid is a second `Space`, built from the same materials with
  the model's objects set aside, which brings its PML and its faces as
  any grid's. `subgrid::coupling::Outer` holds it and the coupling.
- **The coupling in E and H.** In the solver's terms the interpolation
  is E_fine = Σ w E_coarse (bilinear across the coarse edge, constant
  along it), since the voltages' weights carry the edges' lengths. A
  coarse E of the surface is stepped anew after the coarse update, from
  its value before it: Δt / (M l) times the coarse H outside and the
  fine H around the fine edges it feeds, each times its dual length (a
  fine face in the surface reaches half its fine cell in and half the
  coarse cell out). The coarse H the box covers and the coarse E inside
  it are held at 0. The lists are flat rows, run over the pool's
  threads: on the RFID tag they take 2 s of 42.
- **Box and lines.** The box spans the model's objects but those of
  the background's material (a project's vacuum filler would otherwise
  span the domain), its sheets, wires, elements and ports, and the
  outputs' points and regions, widened by `subgrid_margin` background
  cells. Inside it the coarse lines group the fine ones greedily, up to
  `ratio` fine cells and no larger than the background's cell, so the
  ratio varies where the fine cells are already large; the coupling
  takes any nesting, from the lines' positions. Outside, the coarse
  lines are meshed anew from the box's face cells up.
- **The time step** is the fine box's; the coarse grid is built with
  the Courant number that gives it the same.
- **Recording** reads the fine box only; the coarse grid adds its
  energy to the decay criterion.

On the RFID tag the full mesh's 442 k points become a fine box of 54 k
and a coarse grid of 115 k at ratio 4, and the run takes 41 s instead of
71 s. The steps no longer cost what the cells say: the coarse grid is
mostly PML (24 of its 61 lines along x), which costs more per point,
and its update takes 24 s against the box's 13. With a margin of 2 cells
the tag's resonance and S₁₁ agree with the full mesh's (S₁₁ within
0.001); with 1, 2 MHz lower.

## Phase 3 as built

`fdtd_3d_gpu` subgrids too ([solver](../solvers/fdtd-3d-gpu.md#subgridding)).
The coarse grid is a second instance of the GPU engine, built from its
`Space` with no recording mesh, corrections or elements, and attached to
the fine box's (`Gpu::attach`). Its kernels are encoded in the fine
box's batches, step by step, with the coupling's own small module and
bind group: `after_h` holds the covered H and keeps the surface's E,
`sums` takes the fine faces around each fine edge of the surface,
`surface` steps the coarse surface's E and `set_fine` interpolates the
fine surface's E. The coarse E inside the box is not held on the GPU:
every H around it is held at 0, so it stays 0. The coarse grid's energy
partial sums are copied after the fine box's and added where the stop
reads them.

What it measured: folding `sums` into `surface` made the coupling
slower (2 600 threads each walking its fine edges' faces against 19 000
short ones), so they stay two kernels. At ratio 4 on the RFID tag the
step's GPU time fell from 113 to 88 µs, the run from 6.1 to 5.6 s: the
fine box's updates shrink as the CPU's do, but each of the coarse
grid's six dispatches costs some 5 µs whatever it does. Phase 4's local
time steps would step the coarse grid every `ratio` steps, taking most
of its share.

## Phase 4: local time steps, the prototype

The coupling of phases 1 to 3 steps both grids at the fine time step, so
the coarse grid pays for the fine one's limit. With local time steps the
coarse grid steps Δt and the fine box p substeps of Δt/p.

**What fails.** The fine box has to step physically, as ordinary
leapfrog steps of its own fields, since its elements, sources, diodes
and dispersive media live in its update. Diaz and Grote's LTS-LF steps
the fine unknowns through fictitious substeps (from zero velocity, with
the coarse pull held), so it would not keep them; and it is the scheme
whose narrow bands of instability the FIT experiment met. An explicit
coupling of physical substeps cannot keep the energy either. The fine
box's energy changes by the held hanging voltages times its faces' pull,
summed over the substeps. The coarse surface's E-centered energy pairs
its pull with (eⁿ + eⁿ⁺¹)/2. They match only if the hanging voltages are
held at P (eⁿ + eⁿ⁺¹)/2, and eⁿ⁺¹ in turn depends on the fine box's pull.
Holding P eⁿ, interpolating in time, or lagging the pull by a step each
leaves a residue that does not telescope, and a lag anti-damps.

**What holds.** Solve for it, as Collino, Fouquet and Joly's conservative
space-time refinement does (J. Comput. Phys., 2006):

1. The coarse grid's H step, then its E step everywhere but the
   surface's fine part.
2. eⁿ⁺¹ on the coarse edges of the surface from
   (I − Δt/2 M⁻¹ Pᵀ R P) eⁿ⁺¹ = e* + Δt M⁻¹ Pᵀ q₀. Here R is the response
   of the averaged fine pull to held hanging voltages from rest, and q₀
   is the fine pull with the voltages held at P eⁿ/2 from the current
   state. The system is constant and symmetric positive definite.
3. The fine box's p substeps with the hanging voltages held at
   P (eⁿ + eⁿ⁺¹)/2. The coarse surface takes their pull averaged by the
   trapezoid rule, from the half step before the first substep to the
   last.

The coarse grid's energy taken at whole steps and the fine box's at half
steps then change by exactly opposite amounts. Each is positive under
its own grid's Courant limit, so the scheme is stable at the coarse
grid's own limit and the fine box's, whatever p is: no trials, no bands.

`subgrid::local` builds it on phase 1's grids, solving densely. On the
loaded cavity with the box refined by 3:

| Coarse Δt (× its limit) | Substeps | Energy kept to |
|---|---|---|
| 0.99 | 3 | 8·10⁻¹⁴ over 10 500 steps |
| 0.95 | 4 | 7·10⁻¹⁴ over 10 900 steps |
| 0.7 | 3 | 7·10⁻¹⁴ over 14 800 steps |
| 0.5 | 2 | 9·10⁻¹⁴ over 20 800 steps |

The lowest resonance is 11.0849 GHz, against 11.0907 fully fine and
11.0760 with both grids at the fine step.

**What it would cost in the solver** (estimated before it was built; see the next section for what it did cost). q₀ needs the fine box run from its
current state before eⁿ⁺¹ is known. Only a shell about p fine cells deep
reaches the surface's pull within a coarse step, so a trial run of that
shell suffices; the shell must hold only the background (the margin's
job). The real run follows with the solved voltages. On the RFID tag's
flat box (74 k points, 23 600 hanging edges), a shell 4 to 5 cells deep
is some two thirds of the box. On the CPU at ratio 4 that is about
13 s fine, 9 s shell, 6 s coarse and 2 s coupling: some 30 s against
the 41 s of phase 2, 1.4 times faster, and 2.4 times faster than the
full mesh's 71 s. On the GPU the shell's two dispatches per substep and
the solve's iterations cost about what the coarse grid's skipped
dispatches save, so it would gain little there.

## Phase 4 in the CPU solver

Built as the `subgrid_steps` setting, `local` by default, `shared` on
request; the GPU steps both grids together. Per coarse step:

1. Before the fine box's first substep: the coarse grid's H and E steps
   but the surface's fine part (e*), and the hanging voltages held at
   P (eⁿ + x̂)/2, with x̂ = 2eⁿ − eⁿ⁻¹ foreseen.
2. The fine box's p substeps, as ever, summing its pull by the trapezoid.
3. After the last: eⁿ⁺¹ solved from K x = D (e* + F Pᵀ q − x̂) + K x̂, by
   conjugate gradients from x̂. Here K = D − ½ diag(l) Pᵀ R P, with
   D = l/F and F the coarse surface's step per unit of its faces' sum.
4. The fine box's response from rest to its surface held at
   P (eⁿ⁺¹ − x̂)/2 over the same p substeps, added to its fields and
   pull. It spreads from the surface a point per substep, so only that
   shell is stepped (`Fields::update_shell`).
5. The coarse surface's E from the corrected pull.

The result is exactly the trajectory of the surface held at
P (eⁿ + eⁿ⁺¹)/2, so the energy argument of the prototype holds; x̂ only
sets how large the correction is. K comes from the response to each
coarse edge of the surface, probing edges at once when they lie farther
apart than the response reaches. It is symmetric to 10⁻¹⁷ on both cases
below, which the build checks. The box reaches `ratio + 3` of its own
cells past the model, so that the response's shell holds only the
background. p is as many fine steps as fit the coarse grid's own limit,
`ratio` at most.

Measured on 32 threads. The first build:

| Case | Shared | Local | p | S₁₁ vs fully fine |
|---|---|---|---|---|
| Fed dipole, ratio 3 (coarse 237 k, fine 7 k points) | 2.3 s | 2.9 s | 2 | 0.0005 → 0.0004 |
| RFID tag, slow point, ratio 4 (coarse 113 k; fine 74 k shared, 80 k local) | 42.5 s | 50 s | 4 | within 0.001 |

On the tag the coarse grid's steps fell from about 24 s to 7.4 s, but the
local steps' own work took more:
- 17 s for the response's shell updates;
- 4.1 s for the solves (6 iterations each, 9 956 of them);
- 3 s to build K (1 522 probes);
- 2 s to drain the response into the fields;
- 1.2 s for the right-hand sides.

The shell was handed to the threads as equal counts of row pieces. Rows
next to the box's faces run whole while the rest are short stretches, so
a few threads did most of the work. Each update also listed its rows
anew. Now each substep's shell is listed once, when the system is built
(`fields::Shell`), and cut into four pieces per thread of equal work,
each row counted as its points plus 16 to start. The solve runs on the
pool too, two passes over the rows per iteration, once the surface has
more than 256 edges.

After both, and on larger domains (the ignored test
`local_steps_speed`; stepping and setup, not the fully fine run):

| Case | Fully fine | Shared | Local | p | S₁₁ vs fully fine, shared / local |
|---|---|---|---|---|---|
| Fed dipole, 160 × 160 × 200 mm, ratio 3 | | 2.2 s | 2.5 s | 2 | 0.0005 / 0.0004 |
| RFID tag, slow point, ratio 4 | 71.5 s | 43.2 s | 41.7 s | 4 | within 0.001 |
| Dipole, 400 mm cube of air, ratio 4 | 13.3 s | 10.4 s | 7.2 s | 2 | 0.0005 / 0.0003 |
| Dipole in a 40 mm cube of ε 6, 400 mm of air, ratio 4 | 28.1 s | 18.3 s | 13.7 s | 3 | 0.0005 / 0.0009 |
| The same, ratio 5 | 27.9 s | 18.6 s | 14.6 s | 3 | 0.0005 / 0.0008 |
| The same, 600 mm of air, ratio 5 | 83.0 s | 57.2 s | 28.4 s | 3 | 0.0005 / 0.0008 |

p stays at 3 at ratio 5: the coarse grid's own smallest cells, graded
down towards the box, set its limit. Local steps pay as the coarse grid
grows against the box, and lose only on small domains, where each
coarse step's fixed costs (dispatches, the solve) outweigh what they
save. So `local` is the default.

## Local refinement: boxes in boxes

Status: accepted on 2026-12-25 ("I care about the software performance in
general"): a tree of fine boxes found automatically, subgridding on by
default once the validation suite passes, and small vias as thin wires.

### Why one box is not enough

The one box spans the whole model, so inside it every line a small
feature needs still runs through the model. Meshed with their own
setups, eleven projects put most of their cells in slabs, fine along one
or two axes only (fine: below a quarter of the largest cell):

| Project | Cells | Smallest | Fine along 3 axes | Slabs | If only the 3-axis fine cells stayed fine |
|---|---|---|---|---|---|
| KiCad match, imported | 1 641 k | 30 µm | 4.8 % | 80.9 % | 6.8× fewer |
| Drawn match | 1 688 k | 30 µm | 4.8 % | 80.6 % | 6.9× |
| RFID tag, flex PCB | 463 k | 354 µm | 6.6 % | 77.5 % | 4.8× |
| RFID tag, coupled loop | 499 k | 177 µm | 7.1 % | 78.2 % | 4.9× |
| probe-fed patch | 500 k | 242 µm | 0 | 51 % | 5.0× |
| Wilkinson divider | 356 k | 91 µm | 27 % | 73 % | 3.3× |
| axial helix | 745 k | 288 µm | 0 | 24 % | 3.6× |
| Y-junction circulator | 458 k | 267 µm | 5.2 % | 94.8 % | 5.6× |
| wire dipole, Mie sphere, magic tee | | | | 0–5.5 % | 1.2–2.2× |

(The last column is a bound: the rest at the largest cell, with no
grading between.) On the two boards, the via fence's barrels alone make
half the cells: with `cells_per_radius` 0 they mesh to 809 k and 845 k.
Relaxing the other rules gains little elsewhere (`sheet_cells` 0: 1.4×
on the RFID tags, nothing on the rest).

### The plan

1. **Small vias and cylinders as thin wires.** A barrel whose radius is
   small against the cell the rest of the model asks for there runs on
   the solver's subcell wire model, with no lines of its own; larger
   ones stay meshed.
2. **The coarse grid carries what the model's surroundings hold**:
   plane waves (the TF/SF box on the coarse grid), far-field boxes, and
   waveguide ports, whose box reaches the domain's face.
3. **Several boxes.** The features are clustered by the cell size they
   need; each cluster's box is meshed on its own, and boxes merge where
   one box costs fewer cells than two. Each couples to the coarse grid
   as the one box does.
4. **Boxes in boxes.** A box may hold finer boxes, and objects may cross
   a box's surface, such as a board's substrate and planes around a
   via's box: the coupling takes materials on both sides from the same
   samples, and a conductor's edges are held on both.
5. **Local time steps per level**, each box stepping its own step, as
   phase 4 does for one box.
6. **On the GPU.**
7. **On by default**: a setting `subgrid`, `auto` or `off`, once the
   validation suite runs to its tolerances with it; the run notes the
   boxes it made. Built 2026-12-26 with an `on` as well
   ([below](#built-on-by-default)).

Each phase is measured on these projects: cells, time step, run time,
and the change of their S-parameters against the full mesh.

### What the papers add

Status: proposed on 2026-12-26, after reading the subgridding papers,
for discussion before phases 2 to 5 are built.

**The coupling stays.** Yan and Jiao (IEEE T-MTT, 2017), Zeng and Jiao
(IEEE TAP, 2020) and Deng et al. (IEEE TAP, 2023) all build the scheme
phase 1 built: fine edges on the box's surface interpolated from the
coarse ones (P), the coarse surface stepped through Pᵀ, so that the
system is symmetric and stable below the Courant limit. Bekmambetova,
Zhang and Triverio (IEEE TAP, 2018, with its 2022 corrections) reach a
stable scheme from the other side: each grid as a system that cannot
make energy, the fine samples along a coarse edge constant, and a small
constant solve per coarse edge. Neither is more accurate than ours by
what they show: their tests are cavities and long pulses against
reference runs, at the first order the interface costs every scheme
(phase 1's 0.08 %).

**What it means for materials across a surface.** The energy argument
holds for any positive masses and any P, so a box whose surface cuts
substrates and planes stays stable by construction, as Triverio et al.
prove for material traverse and test with copper and lossy blocks
across the surface. What needs care is accuracy:

- *Dielectrics.* A coarse surface edge takes the ε of the material
  around it from the same samples on both sides (Triverio's half-cell
  averages); a hanging fine edge's mass lumped onto it through Pᵀ
  already does so.
- *Conductors.* A fine edge must not read a coarse edge across a metal
  sheet, or the field leaks through it. Deng et al. (IEEE MWTL, 2025)
  mask P per side of the sheet and split the coarse face it cuts. The
  simpler way here: a box keeps the coarse lines, ratio 1, along the
  normal of any sheet that crosses its surface. A board's planes and
  layers then lie on lines both grids share, every fine edge reads
  coarse edges on its own side, and P needs no mask. Boxes around
  vias and gaps on a board refine x and y only, which is what the
  boards need: their smallest cells are 30 to 37 µm across the board
  and 254 µm through it. The coupling already takes a ratio per axis.

**Local time steps stay Collino's.** Zeng and Jiao's local steps split
each surface E into a coarse part and a fine part stepped at their own
steps and added; their stability argument is made in the frequency
domain, without the time-domain energy balance that phase 4's prototype
showed every explicit coupling of physical substeps breaks. Phase 4's
scheme is proved and keeps its energy to 10⁻¹³; it stays, per level.

**Built 2026-12-26: dielectrics across the surface.** The box spans
conductors, sheets, wires, elements, ports and outputs only; the coarse
grid keeps the dielectrics, its cells near the model as fine as the
densest asks. Each surface edge takes ε and σ from the material at it,
and a lossy one steps by the trapezoid in σ, shared and local. The
traverse test (`a_dielectric_across_the_boxs_surface_scatters_as_on_the_fully_fine_grid`):
an εr 3 block beside the fed dipole, cut by the surface, lossless and
with σ 0.05 S/m, keeps S₁₁ within 0.005 of the fully fine run, so
Triverio et al.'s claim holds here too.

**Built 2026-12-26: plane waves and far fields.** Rather than teach the
coarse grid the total-field correction and the Huygens surface, both
boxes move inside the fine box, two cells and one cell inside its faces,
which the solver treats as open faces (`Space::boxed`); the coarse grid
carries the scattered field alone. A conducting sphere 7 mm across in
a 90 mm domain backscatters within 1 % of the Mie series and 0.5 % of
the fully fine run, on the CPU and the GPU, and the fed dipole's
directivity stays within 0.2 %
(`a_subgridded_sphere_and_dipole_scatter_and_radiate_as_on_the_fully_fine_grid`).

**Not adopted.**

- *HIE-FDTD* (Wang et al., IEEE T-MTT, 2014; its CPML, Zhai et al.,
  IEEE AWPL, 2015): implicit along one axis, so the time step follows
  the other two. On the eleven projects the smallest cells lie in the
  plane of the boards, so it would not lengthen their steps, and every
  feature on an implicit axis (elements, wires, conformal walls) would
  need a new update. Revisit for models thin along one axis only.
- *SBP-SAT subgridding* (Liu et al., IEEE TAP, 2025): stable too, but
  it changes the update next to the interface; nothing here needs it.

**Tests that check the papers' claims here.**

1. Triverio's material traverse: a copper block and a lossy dielectric
   (εr 3, σ 0.05 S/m) across one face and across an edge of the box,
   against the block inside it and the full mesh.
2. A thin metal plane through the box's surface, as in Deng et al.,
   against the full mesh: the ratio-1 rule must leak nothing.
3. A million steps with random ε and σ on both sides of the surface:
   the energy stays bounded (lossless: constant).
4. Then the eleven projects: cells, step, time and |ΔS| against the full
   mesh, per phase.

**How the boxes are found** is the solver's own design; no paper covers
it for FDTD. Each feature already asks the mesher for a cell size near
it (edges, curvature, wires, gaps). Features asking cells below the
coarse cell over the ratio are clustered into boxes; two boxes merge
where one box costs fewer cell-steps than two (with local steps a box's
cells cost its substeps); a box's own features asking finer still make
the next level inside it. The coarse lines outside every box grade from
the boxes' cells as the mesher grades now.

### Several boxes: the grid tree

Decided 2026-12-26, before building phases 3 and 4.

- **The model grid keeps the parts.** The solver's own grid, today's
  fine box, keeps every port, element, source, wire feed and output:
  all their machinery (the elements' engine, the ports' launch, the
  sampling) runs on one grid, as now. The coarse grid stays around it.
- **Boxes are passive.** A box is a finer grid of its own inside the
  model grid, holding geometry only: conductors, dielectrics, sheets
  and thin wires (vias). It steps its own fields and couples to its
  parent with the coupling the model grid has with the coarse grid,
  the parent on the coarse side. A box may hold boxes: boxes in boxes
  are the same tree one level deeper.
- **Meshing per grid.** The model grid is meshed without the features
  its boxes take, so their lines no longer cross it; each box takes its
  parent's lines inside it, each a line of the box too, and adds its own
  features' breakpoints and cell sizes, grading from its faces.
- **What a box takes.** A conductor, sheet or wire whose cells (its
  breakpoints' spacing, edge refinement, curvature, wire radius) would
  be finer than the parent's cell over the ratio is clustered with its
  neighbors; clusters merge while one box costs fewer cell-steps than
  two. A cluster that holds a part's edge or an output's point stays on
  the model grid, meshed as now.
- **One time step first.** Every grid steps at the finest box's step;
  local steps per level follow (plan step 5).

#### Built: boxes in boxes

- **Which features.** Conductors, resistive sheets and wires no larger
  than 4 of the parent's cells along every axis, whose fully fine mesh
  is finer there than the parent's cell over the ratio; the parent's
  cell is the background's, finer inside a denser dielectric that
  reaches the feature. Large features (a board, a long arm) stay on the
  model grid.
- **Clustering.** Each feature's box reaches the subgrid margin (in the
  parent's cells) past it. Two boxes merge while they overlap, lie
  closer than two parent cells, or the box over both is no larger than
  the two. A box that holds a part's end, a path's end or an output's
  point, comes within two cells of the grid's faces, or cuts a
  conductor, sheet or wire it does not hold, leaves its features on its
  parent grid.
- **Nesting.** Inside a box, the same rules plan boxes of its own from
  the features it holds, at the box's cell, up to three levels deep.
  A box with boxes is meshed again with their features left out and
  their faces as its lines.
- **Meshing.** The model grid is meshed with the boxes' features left
  out and the boxes' faces as lines of its own. Each box takes the
  grid's lines inside it as lines of its own and meshes between them
  with every feature, its own wires and the sheets that reach it.
- **Time steps.** With `subgrid_steps` `shared`, every grid steps at the
  Courant limit of the finest. With `local`, the model grid steps at its
  own limit and each box takes as many steps per parent step as its own
  limit asks, its surface held and then solved for as the coarse grid's
  is around the model grid ([phase 4](#phase-4-in-the-cpu-solver)). The
  fine box of the coarse grid reaches two cells past the boxes.
- **Fallback.** A box that cannot be coupled (a conductor's walls in its
  parent change the points its surface uses: a fixed distance cannot
  tell this at every level) leaves its features on its parent, and the
  model is meshed and planned again; the run notes the box and why. If
  the model grid itself cannot be built with boxes, it runs on the fully
  fine mesh.
- **Not yet.** Boxes step on the CPU only: on the GPU the model keeps
  the fully fine mesh. Mirror planes are off with boxes.

Validation: a PEC sphere of 8 mm radius 12 mm from a fed dipole's
feed, ratio 3. The fully fine mesh's lines through the sphere change
the dipole's own cells: an invisible sphere (ε 1.0001) with the same
lines moves S11 by 0.0149. The sphere's own effect, against that
invisible one, is up to 0.0279 in |S11|; the boxed run is off the fully
fine one by 0.0073 with shared steps and with local ones (2 steps per
parent step), and leaving the sphere out by 0.0331. A sphere of 1.5 mm
radius 8 mm above it goes to a box in the first box: with local steps
(3, then 9 steps per parent step) the run is off the fully fine one by
0.0097, shared steps by 0.0098 in seven times the time; the second
level's surface adds its own interpolation.

### Built: on by default

`subgrid` is `auto` by default, with `on` and `off`; `subgrid_ratio`
runs from 2 to 5, 3 by default. Auto subgrids where the fine box's and
the coarse grid's points come to under 70 % of the full mesh's: on a
model whose mesh is nearly uniform (a sphere in a box) the coarse grid
is the full mesh again and the coupling only costs time, so the CPU ran
the Mie sphere in 18 s subgridded against 9 s. On subgrids wherever the
model allows it, and the tests of the coupling, whose models are small,
use it. Tests that do not test subgridding hold it off.

Automatic padding grows to the larger of `subgrid_margin` and the cells
the box keeps (`subgrid_ratio` + 3 for local steps, 4 around a wave's or
far field's box), plus 2 · `subgrid_ratio` + 2 background cells.

Validation on the 11 projects (their own setups, on the GPU solver: one
fine box, and the small ones again on the CPU, boxes and local steps):

| Project | Subgridding | Largest change against the full mesh | Run time |
|---|---|---|---|
| KiCad match, imported | fine box 297 k, coarse 576 k | \|ΔS\| 0.0003 | 577 → 339 s |
| Drawn match, exported | fine box 307 k, coarse 594 k | \|ΔS\| 0.0002 | 583 → 348 s |
| RFID tag, flex PCB | fine box 76 k, coarse 165 k | \|ΔS\| 0.0002 (CPU too) | CPU 63 → 42 s |
| RFID tag, coupled loop | fine box 85 k, coarse 177 k | \|ΔS\| 0.0003 (CPU too) | CPU 135 → 87 s |
| c26 dipole | 95 % of the points: full mesh under auto; on: | \|ΔS\| 0.0003, directivity 0.6 % | – |
| c32 Mie sphere | 118 %: full mesh under auto; on: | RCS 1 %, directivity 1.1 %, E's phase after the fix below | slower |
| c28 patch, c30 helix | padding set by hand leaves no room | – | – |
| c15 magic tee, c50 Wilkinson, circulator | waveguide ports: not yet | – | – |

The Mie sphere found a bug: a plane wave was timed from the fine box's
corner, not the domain's, so the far field's phase moved with the box
(1.6 rad at ka = 3; [pitfall](pitfalls.md#a-subgridded-far-field-whose-phase-moved-with-the-box)).

**Still open:**

- **Waveguide ports on magnetic faces**, and local time steps with a
  box that reaches a face; see [waveguide ports](#built-waveguide-ports).
- **Energy balances, monitors of the whole domain, periodic faces**:
  not carried either; such a model runs on the full mesh with a note.
  (Until the merge with dev these failed the run: a test of mirrored
  ports with an energy balance found it.)
- **Plane waves' and far fields' boxes on the coarse grid**: they lie
  in the fine box, which then spans the dielectrics; moving them out
  would shrink the box on scattering models.
- **Boxes on the GPU**: the GPU steps the one fine box; boxes in boxes
  run on the CPU.

### Built: waveguide ports

Status: proposed on 2026-12-26 at the user's request ("Build waveguide
ports under subgridding") and built as proposed the same day, at their
word ("Build as proposed"); see [as built](#as-built) below the plan.

A waveguide port measures three cells inside the PML's inner edge, and
its line runs on unchanged out through the PML to the domain's edge
([ports](../solvers/fdtd-3d.md#ports)). So the fine box has to reach
that face, PML and all, and the line keeps its fine cells all the way.

**What it would save.** An estimate on the mesh of every saved project
with waveguide ports (a box over the cells below a quarter of the
largest, reaching each port's face; points of the box plus the coarse
grid, against the full mesh):

| Projects | Points left |
|---|---|
| Wilkinson- and branch-line-like probes | 37 to 41 % |
| c50 branch-line couplers and Wilkinson dividers | 47 to 78 % |
| Y-junction circulator | 72 % |
| c20 ferrite slab | 63 to 69 % |
| straight guides, coax, irises, filters, magic tee (62 projects) | 100 % |

Closed guides gain nothing: their line is the whole cross section.
Boards in open space with ports on their edges gain the most, and on
those the box's sides cross the port face's PML.

**The plan:**

1. **The box reaches a face.** Where a port sits on a face, the box
   runs along that face's normal to the domain's edge. Its surface
   there is the domain's boundary, not an interface: the fine box takes
   that face's PML (lines with `End::Open` at that end, which `Line`
   already allows per end), with the same profile by depth as the
   coarse grid's, so both PMLs agree where they meet. The port is then
   built on the fine box as now, so its checks and measuring stay as
   they are.
2. **The PML keeps its cells.** Inside the PML the coarse grid groups
   one fine cell per coarse cell along the port's normal, so it keeps
   the PML's cell count beside the box. The grouping is greedy per
   cell already, so this is a rule on where groups may form.
3. **The interface inside the PML.** Where the box's sides cross the
   PML, the coupling's rows take the stretched terms: each coarse
   surface E and each hanging fine E there keeps the CPML's auxiliary
   for every derivative along a stretched axis, at its own position,
   and the transpose sums the hanging edges' stretched curls. A cheaper
   variant leaves those rows unstretched and lets the PML absorb what
   they reflect; the tests decide between the two.
4. **Placement.** The box's sides must stay a margin from the port's
   region, as from the model: at grazing incidence a subgrid interface
   reflects far more than at normal incidence (Celuch-Marcysiak and
   Rudnicki, "On the effect of total reflection on subgridded FDTD
   meshes", AP-S 2004), and
   a guided wave runs along those sides. A port over a whole face makes
   the box span that face.
5. **GPU.** The GPU steps the fine box with the same lists; the
   stretched rows come to its kernels after the CPU's pass.

#### As built

- **Reaching a face.** `subgrid::faces` marks each port's face, and
  across a port without a region its face's sides; `boxed` runs the box
  to those faces, to an electric face it would come within two of its
  cells of (a board on its ground: 18 saved projects were refused along
  z for it), and to an open face the model reaches (a ground plane
  running out through the PML). On a face it reaches, the box's first fine cell is a
  coarse cell too, so the PML that `Line` grows from it is the same on
  both grids, cell for cell. The fine box's line there ends as the
  domain does. A box that would reach every face is refused: it would
  leave the coarse grid nothing.
- **The coupling.** A face the box reaches has no surface; edges on the
  domain's face are held by both grids, at a wall or behind the PML.
  Each surface and hanging edge's faces are tagged with the axis their
  difference runs along; those along an axis in whose PML the edge
  lies form a group, summed, divided by κ there and given a ψ of its
  own with the CPML's b and c at the edge's place on its grid. The
  stretched variant was built and is what the tests measure; the
  unstretched one was not needed.
- **Local time steps** do not take the stretched rows: a box that
  reaches a face steps both grids at its step, with a note. A port on a
  magnetic face is refused: the magnetic wall's E is free on the face,
  which the coupling's edges there would have to take.
- **GPU.** The sums and the surface kernel loop over each row's groups,
  ψ in a seventh buffer, the surface's groups first.

**Measured** (`a_subgridded_line_ported_on_its_faces_matches_as_on_the_full_mesh`):
an air microstrip 2 mm wide, 1 mm over its ground, with a 10 mm open
stub, ported on both x faces over 40 × 20 mm: S within 0.001 of the full
mesh's, the stub's dip at the same 7.13 GHz, on an electric floor and on
a ground sheet that runs out through the x and y faces' PML (the box
then reaches four faces); the GPU within 10⁻⁶ of the CPU.

**On the saved projects** the estimate above was too hopeful. It counted
fine cells, but the c50 couplers and dividers run their ground and
substrate out through every side face with little air above, so their
box would fill the domain, and they record an energy balance besides;
the circulator's ports take whole faces. They keep the full mesh, with
a note saying why. The gain is on boards with room around them, as in
the test. A port region that cuts the line's field misled the first
comparison. Over 16 × 6 mm, the full mesh's straight line reflected
0.084 at 2 GHz and the subgridded one 0.020. A wider domain left the full
mesh's 0.079, and an 8-cell margin, whose sides then lie where the full
mesh's cells are coarse already, reproduced the full mesh exactly. With
the generous region both reflect 0.003. So the walls of a tight region
reflect on any mesh, and a box's sides near them change how much.

**Tests:** a microstrip line and a branch-line coupler in open space,
ported on the x faces, give the full mesh's S-parameters within 0.003;
a closed guide with `subgrid` on (the box spans every face) gives the
same as the full mesh; a long run keeps its energy from growing.

**Papers.** No paper found on IEEE Xplore or among the downloaded ones
runs a subgrid interface through a PML or ports a subgridded line; the
dissipation-theory and SPD subgridding papers truncate their domains
with a PML well away from the subgrid. Two papers are worth reading
before building: Celuch-Marcysiak and Rudnicki's on total reflection (above)
and Arai, Mifune and Matsuo, "Space–Time PML and Subgrid Connections for
Finite Integration Method" (IEEE Trans. Magnetics, 2016), which joins subgrids to a PML in FIT,
the formulation our coupling comes from.

### Vias on boards

Step 1 of the plan is built: a straight metal cylinder whose radius is
below `thin_cylinders` (0.3) of the cell its surroundings ask for runs
as a thin wire, and goes back to a solid where the mesh around it comes
out finer than a wire of its radius takes. Checked on 2026-12-26 on the
boards, none of their barrels thins: the KiCad match's ground pins,
0.15 mm in radius, sit among cells the traces and pads ask for, a
fraction of a millimeter, and their pads' circles refine the mesh
around them whatever the barrel does. With `thin_cylinders` 0 or 0.3
the mesh is the same, 1 641 144 cells.

**Signal or ground.** The question was whether ground (stitching) vias
should run as wires and signal vias stay meshed, since a signal via's
antipad and pads set its impedance. The net is not what decides it:
a thin wire takes the field around it as a line's, out to its own cell,
so it fails where another conductor comes within that cell across a
gap, which an antipad's edge does. The mesher refines such a gap, the
cells beside the barrel come out finer than the wire takes, and the
barrel is meshed as a solid already. A stitching via's planes touch its
barrel, which a wire's ends take well. So the rule stays the cell, as
built, with no tags.

**Papers.** The thin-wire model's accuracy against its cell (Railton
et al., "Accurate modeling of thin wires in the FDTD method",
ieeexplore 702178) and wires of imperfect conductors (1633189) back the
radius limit; via stitching of reference planes has been studied in
FDTD for EMI (974633), with the vias meshed. No paper found treats a
signal via's barrel as a thin wire.

**Found:** copies of one node share its id, as a board's holes or a via
fence's do, and a cylinder taken back to a solid dropped every wire of
that id, so the others vanished from the model
([pitfall](pitfalls.md#thin-cylinders-that-shared-an-id)). Fixed; no
project has hit it, since no board's barrels thin.

**Next, not built:** a pad wholly inside copper of its own net (a ground
via's pad in a plane) asks for no lines of its own; then a stitching
via's barrel can thin where the planes allow coarse cells. And copies
of an array reach the solver as one object, which `thin_cylinders` does
not take apart, so an array of thin posts stays meshed.

## Choices

- **Structured blocks over a sparse system**: the experiment's sparse
  stepping took 20 to 40 ns per cell on one thread against the stencil's
  15, and the stencil runs on the GPU.
- **One fine box per model**, chosen automatically: a tag, a board or an
  antenna is one compact region. Compact features finer than it needs
  go to boxes inside it (above); boxes in boxes come next.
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
