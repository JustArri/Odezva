# Arrays

Status: noted on 2026-12-16, for 2D and 3D. The array node is built
(phase 4a of the [geometry tree](geometry-tree.md), 2026-12-19): a count
and a step vector per direction, in 1D, 2D and 3D
([geometry](../project/geometry.md#copies)), and with it the index
variables `$i`, `$j`, `$k` (and `$n` for the other copy nodes) in
geometry and elements' values (phase 4b), and ports, sources and outputs
that copy, each copy a terminal of its own, with drives graded by the
indices (phase 4c). Graded materials and the solver side below are to
come.

Antenna arrays, metasurfaces, reflectarrays, photonic crystals and
gratings are many copies of one structure, often with a small change from
copy to copy. Today a project would list every copy as its own object.
Arrays make the repetition part of the project, so that it is edited once,
and let solvers use it, from a whole finite array down to one unit cell.

## In the project

- An **array** repeats a group on a lattice: a count and a pitch per axis
  (a row, a grid, later a triangular lattice and a ring of copies around
  a center). It is a node of the geometry tree like a group, so the
  list's order and transforms apply to it as a whole.
- **Index variables**: inside the array, `$i` and `$j` (later `$k`) are
  each copy's place, from 0, usable in any expression of the repeated
  group, its materials' and elements' values included. That gives:
  - graded metasurfaces and supercells (a patch length as a function of
    `$i`), tapered arrays;
  - per-element phase and amplitude for beam steering, in the drives of
    [simultaneous excitations](simultaneous.md);
  - **space–time-coded metasurfaces**, where each element's modulation is
    delayed by its index, ε(t − `$i` τ): the time-varying materials Odezva
    is for, at array scale.
- **Ports and elements** inside the repeated group repeat with it and are
  named by their index (`p1[2,3]`), so an array of 64 ports is one port
  in the project.
- The canvas draws every copy and lets the user edit one; copies whose
  expressions differ show it.

## In the solvers

From most exact to cheapest, each a choice of the setup:

1. **The whole finite array**, explicitly: every copy meshed and solved.
   The mesher meshes one copy and repeats its lines, so copies see the
   same mesh and do not differ by meshing alone. With many ports, the
   S-matrix comes from one run per port, or from fewer by combining runs
   (active S-parameters exist already).
2. **Infinite array**: one unit cell with periodic (Bloch) faces, the
   phase given by the scan angle, as [2D FDTD](fdtd-2d.md) phase 3 gives.
   It yields the active reflection or scan impedance and the unit cell's
   pattern, without edge effects. Supercells (a few copies with
   different `$i`) run the same way.
3. **Element factor × array factor**: the pattern multiplication below,
   in post-processing, with no new run per steering angle.
4. **One element in an infinite array** by the array scanning method:
   integrating unit-cell runs over the Bloch wavenumbers gives the field
   of a single excited element among infinitely many passive ones, its
   embedded element pattern and mutual coupling to every other element,
   from a handful of periodic runs.
5. **Larger finite arrays from smaller ones**: the embedded patterns of
   the center, edge and corner elements of a small finite array (say 5 ×
   5), placed in a large one; the usual engineering approximation.

The results of 2 to 5 are labeled with what they neglect, so that an
array-factor pattern is never mistaken for a full-wave one.

## Element factor and array factor

The far field of an array of identical elements is, to a good
approximation, one element's pattern times the array factor:

\\[ \mathbf{F}(\theta, \varphi) = \mathbf{F}_e(\theta, \varphi)
\sum_n w_n \, e^{j k \, \hat{\mathbf{r}} \cdot \mathbf{r}_n} \\]

with **r**ₙ each element's place on the lattice and wₙ its complex
weight (amplitude and phase). The element factor **F**ₑ is a vector, so
polarization and cross-polarization come out right; the array factor is
a scalar of the lattice and the weights alone.

- **Which element factor.** The isolated element's pattern neglects
  coupling. The **embedded element pattern**, one element driven among
  terminated neighbors (from a small finite array, from the array
  scanning method, or the active pattern of a unit cell at each scan
  angle), includes it, and then the product is exact for an infinite
  array. The result says which it used.
- **A request on a finished job**, like [Z and Y
  matrices](network-parameters.md): given a job with the element's far
  field, a lattice (taken from the project's array or given) and
  weights, it answers the array's pattern, directivity, gain, side lobes,
  beamwidth and grating lobes. Weights can be a steering angle with a
  taper (uniform, Taylor, Chebyshev, cosine) or given per element.
- **The scan impedance and realized gain** need the coupling too: with
  the array's S-matrix (or the infinite array's active reflection), the
  same weights give each element's active reflection, and the realized
  gain subtracts what reflects. Without coupling data only directivity is
  given.
- **In the GUI**, the pattern updates as the user drags the steering
  angle or changes the taper, since nothing runs again; the array factor
  alone can be shown beside it, with the visible region and the grating
  lobes the lattice allows.
- **Time-varying weights**: for space–time-coded arrays, wₙ(t) periodic
  in time gives each harmonic of the modulation its own array factor, so
  the sidebands steer to their own angles. The product then holds per
  harmonic, with the element factor of each harmonic's frequency.

Pattern multiplication needs far fields, which come with 2D and 3D (in
2D a "pattern" is the far field over the angle in the x–z plane, per unit
length in y).

## Elsewhere

- **CST** builds arrays by transforms with repetition, computes far-field
  array factors in post-processing and runs unit cells with periodic
  boundaries; finite arrays are full models.
- **HFSS** has finite-array domain decomposition: one unit-cell mesh
  reused for every element, which is the idea behind the repeated mesh
  above.
- **Lumerical** and **Meep** script arrays as loops that place objects;
  the repetition is not part of the model.

## Open questions

- Lattices beyond rectangular: step vectors give triangular and oblique
  ones; rings of copies are polar nodes.
- Whether index variables may also reach the excitation's signal
  (per-element waveforms), or only amplitudes and delays.
- How results of a 64-port array are shown: matrices by index, active
  quantities for a chosen excitation, coupling maps.
