# FIT with subgridding (an experiment)

Status: an experiment, built on 2026-12-20 (autonomously, at the user's
request): "think about the time domain solver of CST MWS … try to
implement a solver that takes the good out of it, mesher as well". It
lives in `odezva-solvers-3d/src/fit/` with a benchmark,
`examples/fit_bench.rs`; no solver program uses it. Verdict: it does not
beat the [3D FDTD](fdtd-3d.md), so it stays an experiment. What it
showed is under [Findings](#findings).

## How CST's time-domain solver works

CST Studio Suite's transient solver is the Finite Integration Technique
(FIT, Weiland 1977). On a hexahedral grid FIT is the same leapfrog as
Yee's FDTD, but written as matrices: voltages on the primary grid's
edges, fluxes on its faces, a discrete curl C of ±1, and diagonal
material matrices M_ε and M_ν (Weiland 2008; CERN ICAP 2009). Because C
and Cᵀ are exact discrete operators, the scheme conserves a discrete
energy and stays stable under a CFL limit by construction.

What CST adds on top of that core:

- **PBA, the Perfect Boundary Approximation** (KEK, Linac 1998). A cell
  that a boundary cuts keeps the cut's geometry: its edges and faces
  are shortened to the material inside. Curved metal is not staircased,
  and the time step does not shrink with the cut.
- **TST, the Thin Sheet Technique**: a metal sheet inside a cell, so
  that thin metal does not force fine cells.
- **An automatic hexahedral mesher**: lines per wavelength, a refinement
  at each feature, fixpoints at objects' bounds, and a grading limit.
  Its weak spot is that every line runs through the whole domain, so a
  small feature fills whole slabs of the domain with fine cells.
- **MSS, the multilevel subgridding scheme** (in recent versions): boxes
  of finer cells nested in the grid, so a feature refines only its
  surroundings, with local time steps in the fine boxes.

Its strengths are robustness (explicit, no linear solve, energy
conserving), memory that grows with the cell count only, broadband
results from one run, and stencils that suit GPUs. Its weaknesses are
lines through the whole domain without subgridding, a time step set by
the smallest cell, long runs for high-Q structures, and a mesh that
follows the axes.

Our 3D FDTD already has most of that: a graded hexahedral mesh with
fixpoints, Dey–Mittra conformal metal (PBA's cousin), averaged
permittivity, thin sheets and a GPU path. **The one piece it lacks is
subgridding**, so the experiment built that, on a FIT core where
subgridding comes out stable by construction.

## The design

### The mesh

`Mesh` is a tree of `Block`s. The root is a graded grid over the domain:
15 lines per wavelength at `f_max`, grading at most 1.5. Each block may
hold boxes of finer cells, `ratio` per axis (3 or 2) and one cell of
margin. `Mesh::build` finds the features, each length shorter than one
base cell (an object's extent, or a gap between objects or to a wall),
wanting `cells_per_feature` cells across it, and builds for each a chain
of nested boxes until the cells are fine enough. Boxes are refined only
along the axes that need it: a tall thin post refines x and y, not z.
Boxes that touch at one level merge. A fixpoint (an object's bound)
inside a box becomes a line, and the box's other lines spread evenly on
its two sides, no cell below half the step.

"Lines through", the CST mesher without MSS, is the same mesher with the
refinement written into the root's lines instead.

### The system

`System::build` numbers the edges and faces of every block's cells.
Edges and faces covered by a finer box are left out. A fine edge on a
box's surface that no coarse edge matches is *hanging*: its voltage is
interpolated from the coarse edges around it, piecewise constant along
the coarse edge and linear across it. The curl is then
C = C_fine · P, with P that interpolation. With M_ε and M_ν diagonal
and positive, this keeps the FIT form, so the leapfrog

```text
b⁺ = b⁻ − Δt · C e
e⁺ = e + Δt · M_ε⁻¹ (Cᵀ M_ν b⁺ − j)
```

conserves energy exactly and is stable below Δt = 2/√λ_max(M_ε⁻¹ Cᵀ M_ν C),
on any nesting. `System::time_step` finds λ_max by power iteration and
takes 0.95 of the limit. The masses come from the cell volumes: each cell
gives a quarter of itself to each of its edges along an axis, and half to
each of its faces across one. A hanging edge's mass is lumped onto the
coarse edges it reads. Metal (PEC) zeroes the edges whose midpoints it
holds, and lossy dielectrics add σ to M_ε as in the 3D FDTD.

The tests check this: an empty cavity rings at its analytic modes
within 0.4 %, a box in it leaves them where they were, and boxes through
dielectric and metal keep the energy to 10⁻⁷ over thousands of steps.

### Local time steps

Δt is set by the finest cell, so a box on its own only saves memory.
`fit::lts` uses Diaz and Grote's local time stepping (LTS-LF, 2009) on
e″ = −A e + g, with A = M_ε⁻¹ Cᵀ M_ν C. The voltages whose rows are too
stiff for the coarse Δt (P, by Gershgorin row bounds) take p substeps of
Δt/p, with the coarse voltages' pull held over the step. The split is by
columns, which keeps the scheme symmetric:

```text
w(0) = uₙ, w′(0) = 0,  w″ = −A (I − P) uₙ − A P w + g   over p substeps
uₙ₊₁ = −uₙ₋₁ + 2 w(Δt)
```

Only the fine voltages and their neighbors are substepped. LTS-LF has
no guaranteed CFL bound: it has narrow bands of unstable steps, and slow
instabilities (see the [pitfalls](pitfalls.md#local-time-steps-that-grow-in-narrow-bands)).
`Lts::choose` therefore tries substep counts from 1 to 27, the coarse
step at 1.0 down to 0.5 of the bound, and the fine set grown by 0 to 2
layers. Each candidate runs from random fields for 800 steps; the
cheapest one then must also stay bounded for 6 400 steps.

## Findings

`fit_bench` rings three closed metal boxes with a pulse from 2 to 18 GHz
for 30 ns and finds the resonances:

- **post**: a 24 × 16 × 8 mm box with a 0.5 mm post up to 0.5 mm below
  the lid (a capacitively loaded cavity);
- **three-posts**: three such posts in a box three times as wide and
  long;
- **stub**: a 4 mm stub of 0.5 mm in a 48 × 32 × 24 mm box, a small
  feature in a large domain.

Each scene was meshed at 2, 4 and 8 cells per feature, by lines through
and by boxes ×3 and ×2, and stepped on one thread, globally and with
local time steps. Times are in seconds on one core of a desktop CPU,
the runs sharing the machine, so they compare within a table to some 20 %.
A "–" for local time steps is where the trials chose one substep: the
plain leapfrog, the global run.

### stub

| mesh | cpf | DOFs | global Δt (fs) | global (s) | local p | local setup + stepping (s) | f₁ (GHz) |
|---|---|---|---|---|---|---|---|
| lines through | 2 | 107 890 | 609 | 56 | 1 | – | 5.5949 |
| boxes ×3 | 2 | 90 923 | 227 | 123 | 8 | 52 + 68 | 5.5937 |
| boxes ×2 | 2 | 91 139 | 281 | 105 | 6 | 39 + 68 | 5.5965 |
| lines through | 4 | 130 734 | 289 | 164 | 3 | 137 + 447 | 5.5954 |
| boxes ×3 | 4 | 90 923 | 227 | 167 | 8 | 57 + 75 | 5.5937 |
| boxes ×2 | 4 | 101 367 | 129 | 308 | 6 | 113 + 120 | 5.5929 |
| lines through | 8 | 172 664 | 141 | 492 | 1 | – | 5.5974 |
| boxes ×3 | 8 | 110 394 | 73 | 465 | 9 | 111 + 269 | 5.5914 |
| boxes ×2 | 8 | 116 847 | 60 | 577 | 8 | 76 + 328 | 5.5917 |

### post

| mesh | cpf | DOFs | global Δt (fs) | global (s) | local p | local setup + stepping (s) | f₁ (GHz) |
|---|---|---|---|---|---|---|---|
| lines through | 2 | 16 318 | 520 | 7 | 1 | – | 12.857 |
| boxes ×3 | 2 | 25 643 | 165 | 40 | 1 | – | 13.642 |
| boxes ×2 | 2 | 21 600 | 183 | 29 | 3 | 3 + 46 | 13.167 |
| lines through | 4 | 28 892 | 239 | 27 | 1 | – | 13.533 |
| boxes ×3 | 4 | 25 643 | 165 | 40 | 1 | – | 13.642 |
| boxes ×2 | 4 | 33 450 | 91 | 91 | 3 | 15 + 150 | 13.675 |
| lines through | 8 | 58 652 | 115 | 126 | 1 | – | 13.815 |
| boxes ×3 | 8 | 77 901 | 54 | 545 | 1 | – | 13.859 |
| boxes ×2 | 8 | 54 218 | 47 | 307 | 1 | – | 13.785 |

### three-posts

| mesh | cpf | DOFs | global Δt (fs) | global (s) | local p | local setup + stepping (s) | f₁ (GHz) |
|---|---|---|---|---|---|---|---|
| lines through | 2 | 128 523 | 513 | 84 | 1 | – | 4.6494 |
| boxes ×3 | 2 | 120 035 | 177 | 228 | 4 | 49 + 358 | 4.7144 |
| boxes ×2 | 2 | 102 560 | 196 | 197 | 4 | 83 + 232 | 4.7084 |
| lines through | 4 | 223 026 | 238 | 396 | 1 | – | 4.7190 |
| boxes ×3 | 4 | 120 035 | 177 | 293 | 4 | 52 + 336 | 4.7144 |
| boxes ×2 | 4 | 138 288 | 97 | 567 | 4 | 192 + 485 | 4.7442 |
| lines through | 8 | 456 570 | 115 | 1 234 | 1 | – | 4.7748 |
| boxes ×3 | 8 | 257 511 | 57 | 1 295 | 1 | – | 4.7645 |
| boxes ×2 | 8 | 212 903 | 51 | 1 171 | 1 | – | 4.7425 |

### What they show

- **Boxes cut the unknowns, not the work.** On the stub and the three
  posts boxes need 1.2 to 1.9 times fewer DOFs than lines through (on
  the small post, more), but the global step follows the finest
  cell, which a box makes smaller than the lines' (a ×3 box divides a
  cell into thirds; lines grade into a feature). Globally stepped, boxes
  were slower than lines through in every scene but the finest
  three-posts mesh, where boxes ×2 were 5 % faster.
- **Local time steps pay only for a small feature in a large domain.**
  On the stub, boxes ×3 with 8 substeps took 52 + 68 s against 164 s
  for lines through at the same accuracy (f₁ within 0.03 %), 1.4 times
  faster with the setup and 2.4 times without. On the post and the three
  posts the boxes fill much of the domain: few substeps pay, and lines
  through won, or tied at 8 cells per feature.
- **Setup is the price of a stable LTS.** Plain LTS-LF has narrow bands
  of unstable steps and slow instabilities that a short trial misses.
  Twice a candidate passed 800 steps and then grew by 10⁷ over the run.
  The trials cost a third to a half of the stepping. A provably stable
  scheme (LTS with a stabilized coupling, or a symmetric
  multirate/SBP-SAT coupling) would remove them.
- **The sparse form costs more per cell than a stencil.** The
  experiment's CSR stepping took 7 to 14 ns per DOF·step on one thread,
  about 20 to 40 ns per cell (three edges and three faces each); the 3D
  FDTD's stencil takes about 15 ns per cell, and its GPU path far less.
  The stub's best local gain (1.4×) does not make up for that.
- **Boxes are more accurate on a coarse mesh.** At 2 cells per feature
  the post's f₁ was 7 % low with lines through and 1.3 % with boxes ×3,
  whose ratio of 3 gives the gap more cells than asked. At 4 and 8 cells
  per feature both meshes agree within a few tenths of a percent. On
  the stub, boxes converge steadily (5.594 → 5.591 GHz) while lines
  through drift (5.595 → 5.597).

## Verdict

Not a replacement for the 3D FDTD: on the scenes tried, the FDTD's lines
through the domain on a stencil, and on a GPU, are faster. What would be
worth building, if projects with small features in large domains (a
PCB's antenna in a room-sized box, a fine wire in a wide cavity) become
common:

1. Subgridded blocks *inside* the 3D FDTD, each a structured stencil
   (keeping the GPU path), coupled at the box faces by the constrained
   interpolation here, which the energy argument makes stable.
2. Local time steps per block, with a coupling stable by construction
   instead of trials.

The mesher's per-axis refinement (a tall post refines x and y only) and
its even spreading around fixpoints could help the 3D FDTD's mesher
today.

## Sources

- T. Weiland, "A discretization method for the solution of Maxwell's
  equations for six-component fields", AEÜ 31 (1977).
- T. Weiland et al., "A practical guide to 3-D simulation", IEEE
  Microwave Magazine 9 (2008).
- M. Dohlus, CERN ICAP 2009, on FIT and its codes.
- B. Krietenstein et al., "The Perfect Boundary Approximation technique
  facing the big challenge of high precision field computation", LINAC
  1998.
- J. Diaz and M. Grote, "Energy conserving explicit local time stepping
  for second-order wave equations", SIAM J. Sci. Comput. 31 (2009).
- Dissipation-theory-based subgridding for FDTD, arXiv:1705.02274.
- SBP-SAT subgridding without region split, arXiv:2604.14618: one time
  step for both grids, not local ones.
- F. Collino, T. Fouquet and P. Joly, "Conservative space-time mesh
  refinement methods for the FDTD solution of Maxwell's equations",
  J. Comput. Phys. 211 (2006).
