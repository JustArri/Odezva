# The 2D FDTD

Status: agreed on 2026-12-16; built in five phases, all done by 2026-12-17.

`fdtd_2d` solves [2D projects](project-2d.md): the x–z plane, invariant
along y. It is the 1D FDTD's method on a 2D Yee grid, built to rehearse
3D: shapes on a rectilinear mesh, PML corners, oblique sources, field
monitors on regions, and arrays laid out as 3D will lay them out. It ships
in phases (see [Phases](#phases)), each a solver that runs end to end, so
2D projects can run long before 2D has everything 1D has.

## Two polarizations

With nothing varying along y, Maxwell's equations split into two
independent systems:

| System | Fields | E is | Excited by |
|---|---|---|---|
| **TE_y** (E along y) | Eᵧ, Hₓ, H_z | normal to the plane | waves polarized along y, a current along y |
| **TM_y** (H along y) | Hᵧ, Eₓ, E_z | in the plane | waves polarized in the plane, a current in the plane |

Naming follows the field along the invariant axis, as Meep's "Ez" and
"Hz" runs do (with z out of their plane); "TE/TM" mean the opposite in
waveguide texts, so the GUI and results name each system by its fields
("E along y", "E in the plane") and the API keeps `te_y` and `tm_y`.

- A run steps the systems its drives need, as the 1D FDTD steps one or two
  polarizations ([two polarizations](two-polarizations.md)): a plane wave
  polarized at an angle α is both, each scaled. Diagonal anisotropy keeps
  them apart (Eᵧ sees ε_yy; Eₓ and E_z see ε_xx and ε_zz). A full tensor
  with xy or yz terms couples them; it waits, as it does in 1D.
- Polarization angles on faces are those of the project model: on z faces
  0° is E along x (TM_y) and 90° along y (TE_y); on x faces 0° is E along
  y (TE_y) and 90° along z (TM_y).
- Each system is three arrays the size of the grid. A run that needs one
  system allocates only it.

## Grid and mesher

`rectilinear_2d` meshes x and z apart, as two 1D meshes whose lines cross,
so the cells are rectangles of graded size. It is `rectilinear`, `graded`
and conforming where it can be (on box edges and polygon vertices).

1. **Lines** at the extent's ends and, per axis, at every object's
   bounding coordinates: box edges, polygon vertices, circle and ellipse
   extremes, ring radii. Lines closer than `min_cell_size` merge.
2. Each interval between lines gets **uniform cells** no longer than the
   shortest wavelength of any material it crosses along that axis, over
   `cells_per_wavelength`; the 1D rules for the highest frequency and
   dispersion carry over.
3. Neighboring cells may differ by at most `max_grading` (default 1.5)
   in size, which adds lines where an interval steps from fine to
   coarse. 1D needs no such rule; in 2D, abrupt steps reflect and lower
   the time step's margin.
4. **Settings**: `cells_per_wavelength` (20), `min_cell_size` (10 µm),
   `max_grading` (1.5), and per axis `fixed_lines`: lines the user wants
   kept, such as across a thin gap no object edge marks.

Diagnostics `mesh` grows `x` and `cell_x` beside `z` and `cell_z`, and
`cells_per_wavelength` becomes a 2D array over the cells. The geometry
canvas draws its mesh lines the way the 1D view does
([meshers](meshers.md#in-the-gui)).

## Materials on the grid

Shapes are not aligned with the grid: a circle crosses cells. Each field
component takes the material around it by **averaging over its dual
cell**: the rectangle of the grid around the component, sampled
`subpixel` × `subpixel` times (default 8; 1 is staircasing) with the
outlines' `contains` and the tree's order, last object in front.

- **Tangential and normal**: where an interface crosses a dual cell, the
  component sees ε averaged arithmetically along the interface and
  harmonically across it, weighted by its direction to the interface's
  normal (the averaged gradient of the fill fraction). This is Meep's
  subpixel averaging cut to a diagonal tensor, which keeps the update per
  component; it brings curved interfaces to second-order convergence
  where staircasing is first order and its resonances shift with the
  mesh.
- The same for μ at H components, and σ, σ_m arithmetically.
- **Varying and dispersive** materials do not average with others: a
  component whose dual cell they reach takes the material at its center,
  as staircasing would. Averaging two dispersive responses is a new
  dispersive response, which the update cannot step.
- **PEC** is staircased: a tangential E component inside a perfect
  conductor is held at 0. Conformal PEC (Dey–Mittra) is later.
- What the averaging gave is what the `materials` diagnostic shows, per
  component, so a user sees the effective ε the run used.

## Updates

- **Constant, non-dispersive** components use fixed coefficients, stored
  as small tables indexed by a per-component material index, so the
  update loops over flat arrays with no branching per cell (see
  [GPU-ready solvers](roadmap.md#8-later-with-2d-and-3d)).
- **Varying, dispersive and nonlinear** components keep the 1D FDTD's
  general update, D and B advanced and E and H recovered, as lists of
  the components that need it, stepped after the fixed-coefficient loop.
  So the modulation books, the D and B continuity under a jump in ε, and
  the Newton recovery for χ⁽²⁾ and χ⁽³⁾ carry over unchanged.
- **Time step**: the 2D Courant limit on the smallest cells,
  Δt ≤ 1 / (c √(1/Δx² + 1/Δz²)), refined by the same Gershgorin bound and
  dispersion terms as in 1D, at 0.95 of it.
- **Threads**: the update splits the grid into strips of rows stepped on
  `std::thread::scope` threads, so a 2D run uses the machine without a
  new dependency. `threads` is a setting (default: all cores).

## Boundaries

| Boundary | Implementation |
|---|---|
| `open` | Convolutional PML (CPML) with complex-frequency shifting, 12 cells graded by default (`pml_cells`) |
| `electric` | Tangential E = 0 on the face |
| `magnetic` | Tangential H = 0 on the face |
| `periodic` | The grid wraps; with an oblique wave, Bloch-periodic (see below) |

The 1D FDTD's graded matched PML works for normal incidence. At oblique
angles, at corners where an x and a z PML overlap, and for evanescent
fields near a waveguide, CPML is the standard: stretched coordinates per
axis, which overlap at corners by construction, with the α shift keeping
low frequencies and evanescent waves absorbed. 1D can adopt it later so
both share one PML. The stretch κ (1 to 15, cubic like σ) matters
between metal walls: see
[Quirks and pitfalls](pitfalls.md#growing-fields-between-metal-walls).

An open face still needs a constant, linear, isotropic material along it,
but in 2D that material may change along the face: a slab waveguide
leaving through a PML is the common case. The PML continues each cell's
material outward.

## Symmetries (later)

CST MWS lets each mid-plane of the domain be a symmetry plane: electric
(tangential E = 0) or magnetic (tangential H = 0). Each plane halves the
cells, up to a quarter in 2D and an eighth in 3D. But the structure *and
its excitation* must be symmetric, and the user picks the plane's kind by
hand, knowing which fields the run will have. We can go further. Nothing
here is for phase 1; it is noted so the grid, the boundaries and the
results do not rule it out. The 3D FDTD has begun:
[Mirror planes in the 3D FDTD](fdtd-3d-symmetry.md).

### Mirror planes, with any excitation

The project keeps the whole structure; symmetry is a property of the
domain per axis that the model **detects** from the geometry and the
materials (and a user may turn off), not a boundary the user has to
choose. The solver then runs reduced domains by **superposition**:

- An excitation that is not symmetric, such as one port of a pair on
  either side of the plane, is the sum of an even and an odd part: the
  even part runs on the half with a magnetic wall, the odd part with an
  electric wall, and the full fields are their sum on one side and their
  difference on the other. CST cannot run such an excitation reduced; we
  run it as two half-size runs, which also run in parallel.
- With mirrored pairs of ports, the even and odd runs give both ports'
  columns of the S-matrix at once: two half-size runs in place of two
  full ones. In 2D with two planes, four quarter-size runs give every
  column of four mirrored ports.
- Results come back whole: monitors mirrored with the right sign per
  component, energies and powers summed, ports cut by the plane joined,
  far fields from the mirrored sources. A user never sees a half
  structure unless they ask for the even or odd run's fields, which are
  also the structure's even and odd modes, worth seeing on their own
  (resonances split by symmetry class, for example).
- The model checks the symmetry it uses to 10⁻⁹ of the extent, materials'
  expressions and space-varying ones included; a structure that is only
  nearly symmetric runs whole, with a note why.

In group theory's terms, the runs are the irreducible representations of
the structure's symmetry group (C₂ᵥ for two planes in 2D); mirror planes
are the case that fits a rectilinear grid without interpolation.

### Rotations by 90° and 180°

A structure unchanged by a quarter or half turn about an axis through the
domain's center (a four-leaf metasurface cell, a cross, a square ring)
maps the rectilinear grid onto itself when the mesh is symmetric too.
Its runs are the rotation's orders m = 0…3, each a quarter domain whose
two cut edges are joined with a phase e^{jπm/2}, the way periodic faces
are joined with a Bloch phase. Other angles do not map the grid onto
itself and need a polar or body-of-revolution grid, which is a solver of
its own (below).

### Glide and screw symmetry

Periodic structures are often invariant under a mirror plus half a period
(glide: glide-symmetric metasurfaces and waveguides, whose dispersion has
no stop band at the zone edge) or, in 3D, a rotation plus a translation
(screw: helices). Their unit cell halves: the periodic faces join half a
period apart with a mirror between them. This is a boundary like the
Bloch one of phase 3 with a sign per component.

### Space–time symmetry

A material modulated as a traveling wave, ε(x − v t), the case Odezva's
time-varying materials are for, is unchanged by a shift of one period P
in space together with P/v in time. One period of the structure then
holds the whole problem: its faces join with a time delay,
E(x + P, t) = E(x, t − P/v). In one direction that needs fields from the
future, the same causality problem oblique Bloch boundaries have, solved
by the same methods (fixed wavenumber in a moving frame, or a field
transformation). It is research, not a plan, but it is where symmetry
pays most for us: a long modulated structure becomes one period.

Arrays of identical copies are the same idea at larger scale; they have
a page of their own: [Arrays](arrays.md).

### Bodies of revolution

A 3D structure invariant under any rotation about an axis (a horn, a
lens, a fiber, a coaxial transition) is a 2D problem in r–z for each
azimuthal order m: the body-of-revolution FDTD. It is a solver of its
own on a 2D grid, sharing this one's mesher, materials and recording,
and it gives 3D answers for such structures at 2D cost.

## Sources

- **Plane waves** enter through a total-field/scattered-field (TF/SF)
  rectangle a few cells inside the open faces. The incident field on its
  edges comes from a 1D auxiliary grid along the direction of travel,
  stepped with the main grid, which matches the main grid's dispersion
  at the angle so the TF/SF edges leak below −60 dB. A wave along x or z
  is the case of 0°.
- **Oblique waves across periodic faces** (gratings, photonic crystals)
  cannot hold one angle over a broadband pulse with plain Bloch
  boundaries: the phase across the cell is fixed per frequency. Two
  methods exist:
  - **Fixed transverse wavenumber** (Bloch, as Lumerical and Meep do):
    the run fixes k_x = k₀ sin θ at the center frequency, so the actual
    angle varies across the band, arcsin(k_x / k). It is a plain complex
    field update, stable at the usual time step. Results carry the angle
    per frequency.
  - **Fixed angle** (Lumerical's BFAST, split-field): one angle over the
    band, at the cost of a smaller time step, stability trouble and no
    angles past the critical one.
  We propose the fixed wavenumber first, with the angle per frequency in
  the results and a warning when it differs from the asked θ by more than
  a degree over the band, and a sweep over θ (one run each) for a fixed
  angle. BFAST can come later.
- **Waveguide ports** take a whole face (later a region of one). In 1D a
  port's mode is a TEM wave; in 2D a face crosses layers, so its modes
  come from a **1D mode solver** along the face: a finite-difference
  eigenproblem on the face's own mesh line, per system, giving each
  mode's profile and effective index at the center frequency. Modes go
  in by a TF/SF line and come out by overlap integrals with the stored
  profiles, so S-parameters, reference planes and the energy balance work
  as in 1D. A face in one material is the special case whose first mode
  is the plane wave. Dispersion of the mode profile over the band is
  neglected at first (stated in the results); sampling it at several
  frequencies is later.
- **Field sources** (imported fields) become TF/SF lines with profiles
  along them.

## Elements, discrete ports and point sources

In 1D a lumped element, a discrete port, a voltage or current source and
a current density sit at a z and stand for a sheet across the domain.
In 2D [project-2d](project-2d.md#not-in-2d-yet) left open what they are.
We propose an **edge**, as CST's discrete ports and lumped elements are
in 3D:

- **Between two points** in the plane: an edge along the grid's x or z
  lines, a chain of E components in TM_y. The model snaps the points to
  the nearest mesh lines (the mesher puts lines through them), and an
  edge not along x or z is an issue (`invalid_shape`), as staircased
  slanted elements would change their value with the mesh.
- **At one point**: an edge along y through it, one Eᵧ component in TE_y,
  per unit length in y. That is a line source or a line of lumped
  impedance, such as a wire across a parallel-plate guide.

Both carry the element's voltage V = ∫E·dl and current I as in 3D, and
the 1D circuit, diode and RLC solvers apply unchanged at each edge's
component (a chain of n components divides V among them). Values per
unit length in y come out naturally for the point form: an RLC of R
ohms on a 1 m length.

## Outputs

- **Probes** at a point record the component asked for, interpolated
  bilinearly from the Yee positions to the point.
- **Monitors** on a region record each component on the nodes of the
  primary grid inside it (E and H interpolated there), as a 2D array with
  `x` and `z` as dimensions, per time sample or frequency.
- **Power and energy** are per unit length in y: W/m, J/m.
- **Voltage and current monitors**: E along a path, H around a loop,
  built after the five phases ([design](voltage-current-monitors.md)).
- The recording, stopping, extrapolation, conversion, tone sweeps and
  energy balance live in `odezva-solver` and take samples from the
  solver; they carry over with 2D samplers in place of 1D ones.

## Code

- A crate `odezva-solvers-2d` with the program `odezva-fdtd-2d`, alongside
  `odezva-solvers-1d`, run per job over stdio like every solver
  ([solver programs](solver-binaries.md)).
- What both FDTDs share moves to a crate of its own as 2D needs it,
  rather than being copied: materials as the solver sees them (`medium`,
  with dispersion and sampling), the general update's per-point
  arithmetic, the diode and circuit solvers, and the stability bound.
  1D keeps its tests as they are, as the check that the move changed
  nothing.
- Fields are flat `Vec<f64>` per component, indexed `i_x + n_x · i_z`,
  with the update as loops over index ranges, so a GPU port in 3D is a
  translation, not a redesign.

## Phases

Each phase ends with its tests against analytic or published results and
a release of the solver with its capabilities listing what it takes.

1. **Core.** Grid and `rectilinear_2d`, constant isotropic materials with
   subpixel averaging, PEC, all four boundaries, CPML, plane waves at
   any angle through open faces, probes and monitors, energy-decay stop,
   the mesh on the canvas. Tests: a plane wave in vacuum at 0°, 30°, 60°
   and its TF/SF leakage; PML reflection at those angles; a dielectric
   slab at oblique incidence against Fresnel; scattering from a
   dielectric cylinder against the Mie series in 2D; the convergence
   order of a cylinder's resonance with and without averaging.
   *Done* ([solver](../solvers/fdtd-2d.md)). The oblique slab moved to
   phase 3, since a slab across an open domain crosses the total-field
   box; the convergence test measures the cylinder's scattered field
   rather than a resonance.
2. **Materials.** Dispersion, time- and space-varying materials,
   nonlinear materials, diagonal anisotropy, loss tangents, tables:
   everything the shared `medium` gives. Tests: the 1D slab tests as 2D
   runs at 0°, the time jump of ε in 2D, a modulated grating's
   sidebands. *Done* ([design](fdtd-2d-materials.md)), lossy metal
   excepted; the grating waits.
3. **Periodic structures.** Bloch-periodic faces with a fixed transverse
   wavenumber, the angle per frequency, angle sweeps. Tests: a slab at
   oblique incidence in a periodic cell; a grating's diffraction orders
   against rigorous coupled-wave analysis. *Done*
   ([design](fdtd-2d-bloch.md)), but for the sweeps, which are one job
   per angle until parameter sweeps come, and the grating, which is
   checked by its power balance instead of RCWA.
4. **Waveguide ports.** The 1D mode solver, mode injection and overlap,
   S-parameters, reference planes, the energy balance, extrapolation.
   Tests: slab waveguide modes against the analytic dispersion relation;
   a straight guide's S₂₁ = e^{−jβL}; a ring resonator's resonances.
   *Done* ([design](fdtd-2d-ports.md), [energy
   balance](fdtd-2d-energy-balance.md)).
5. **Elements.** Edges for lumped elements, discrete ports, sources,
   diodes and circuits, voltage and current monitors. Tests: a resistor
   across a parallel-plate guide against its line model. *Done*
   ([design](fdtd-2d-elements.md)); voltage and current monitors came
   after ([design](voltage-current-monitors.md)).

## Elsewhere

- **CST** has no 2D solver: structures invariant in one direction are
  3D models one cell thick between symmetry walls. Its time-domain unit
  cell runs normal incidence; scan angles are the frequency-domain
  solver's.
- **Meep** runs 2D with Ez or Hz polarization, subpixel averaging on by
  default, and Bloch-periodic boundaries with a fixed k, so oblique
  angles vary with frequency.
- **Lumerical** has 2D FDTD with TE and TM, conformal mesh refinement,
  Bloch boundaries and BFAST for a fixed broadband angle, which it warns
  is less stable.
- **Tidy3D** offers both a fixed in-plane k and a fixed angle, and finds
  the fixed angle worth its cost when many frequencies matter.
- **openEMS** has no 2D mode; it runs 3D with one cell and PMC walls.

## Decisions

Agreed on 2026-12-16:

- Elements, discrete ports and point sources are edges: between two
  points along x or z (E in the plane), or at one point along y (E along
  y, per unit length in y).
- Oblique waves across periodic faces fix the transverse wavenumber
  first, with the angle per frequency in the results; a fixed angle
  (BFAST) can come later.
- Curved and slanted interfaces use subpixel averaging from phase 1;
  `subpixel` 1 is staircasing.
- Periodic structures come before waveguide ports.
- What both FDTDs share moves to a crate of its own as 2D needs it,
  rather than being copied.
