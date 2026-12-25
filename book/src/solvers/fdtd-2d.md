# 2D FDTD

`fdtd_2d`, the 2D time-domain solver. It solves Maxwell's equations by
finite differences in time and space (FDTD) on a graded rectilinear Yee
grid in the x–z plane, nothing varying along y. It is a program of its
own, `odezva-fdtd-2d`, that the job service starts per job.

This is all five phases of its [design](../design/fdtd-2d.md): materials
as the 1D FDTD takes them (conductivities, dispersion, loss tangents,
tables, variation in space and time, diagonal anisotropy, χ⁽²⁾ and χ⁽³⁾),
conformal perfect conductors and lossy metal, all four boundaries, plane waves
at any angle in the x–z plane through open faces, Bloch-periodic cells
for plane waves crossing periodic faces at an angle, probes, field
monitors and surface current and charge monitors, voltages and currents,
the energy-decay and duration stops with extrapolation,
waveguide ports with their S-parameters and port signals, and the energy
balance with cross sections, and lumped elements, diodes, Touchstone
blocks, circuits, discrete ports and voltage and current sources on
edges. Current densities and field sources are 1D only.

## Settings

| Key | Group | Takes | Default |
|---|---|---|---|
| `cells_per_wavelength` | Mesh | a number above 0 | 20 |
| `min_cell_size` | Mesh | a length above 0 | 10 µm |
| `max_grading` | Mesh | a number from 1 to 4: how much larger a cell may be than its neighbor | 1.5 |
| `subpixel` | Mesh | a whole number from 1 to 32: samples per axis over each cell where materials meet; 1 takes the material at each field's point (staircasing) | 8 |
| `pml_cells` | Boundaries | a whole number from 4 to 100: cells of PML outside each open face | 12 |
| `stop` | Stop | `energy_decay` or `duration` | `energy_decay` |
| `level_db` | Stop | a number below 0, in dB, when `stop` is `energy_decay` | −40 |
| `extrapolate` | Stop | `off` or `on`, when `stop` is `energy_decay`: stop once the spectra, completed from the modes their signals ring with, settle | `off` |
| `extrapolation_db` | Stop | a number below 0, in dB, with `extrapolate` on: how little the completed spectra may still change between checks | −40 |
| `time_limit` | Stop | `automatic` or `set`, when `stop` is `energy_decay`: when a run whose energy has not decayed ends; automatic is 100 × (signal length + one transit of the domain) | `automatic` |
| `max_time` | Stop | a time above 0, when `time_limit` is `set` | 100 ns |
| `duration` | Stop | a time above 0, when `stop` is `duration` | 10 ns |
| `frequency_points` | Results | a whole number from 1 to 1 000 000 | 1001 |
| `balance_points` | Results | a whole number from 1 to 1001: most frequencies the energy balance is taken at, every k-th of the frequency points | 101 |
| `fourier_sampling` | Results | `every_step`, `auto` or `every` ([sparse transforms](../design/sparse-transforms.md)) | `every_step` |
| `fourier_every` | Results | a whole number from 1, with `every` | 4 |
| `port_mode_frequency` | Ports | a frequency within the frequencies of interest, where ports solve the modes they launch; 0 is their middle | 0 |
| `port_mode_samples` | Ports | a whole number from 1 to 16: mode profiles across the band that ports measure with | 5 |
| `threads` | Performance | a whole number: threads the update splits its loops over, on grids of 4 000 points or more; 0 picks one per 16 384 points, at most half the hardware threads | 0 |

## Fields

The fields split into two systems that never meet in isotropic media:
**TE_y** (E_y, H_x, H_z) and **TM_y** (H_y, E_x, E_z). A run steps only the
systems its plane waves need: E along y is TE_y alone, E in the plane
TM_y alone, any other polarization both. On the Yee grid E_y sits on the
nodes, E_x and H_z between nodes along x, E_z and H_x between nodes along
z, and H_y at cell centers; E at whole steps, H half a step later.

## Mesh

The mesher is `rectilinear_2d`, whose settings are the Mesh group's;
`POST /api/jobs/mesh` gives its mesh without running, and the 2D canvas
draws it (the grid button): its lines, the PML around the extent, and
cells with fewer than 20 cells per wavelength in amber, fewer than 10 in
red.

1. **Breakpoints** along each axis at every object's bounding box, every
   polygon corner (arcs, bevels and paths give their ends and turning
   points), and every element's, discrete port's and source's
   position and end, merged when closer than `min_cell_size`: the first
   is kept, but those ends always are, and geometry that close to one
   gives way.
2. Each material asks for cells no longer than its shortest wavelength
   over `cells_per_wavelength` across its bounding box, at the highest
   frequency, from its largest index over the space it fills, the run's
   time and the band, on every axis (as in the
   [1D FDTD](fdtd-1d.md#mesh)); the background asks for it everywhere.
   The space is sampled on a 33 × 33 grid over each object's box, kept
   where the object is what a point sees.
3. Away from a fine region, or a cell two close breakpoints make small,
   the allowed size grows by `max_grading` − 1 per unit of distance, and
   lines sit where the integral of 1/size reaches whole numbers between
   breakpoints, so neighboring cells differ by about `max_grading` at
   most.
4. Open faces add `pml_cells` cells the size of the last one.

## Materials

Every component sees its material **averaged over its dual cell** (the
area its update stands for), so curved and slanted interfaces converge as
the mesh refines rather than staircase:

- A dual cell touching no object's bounding box takes the background; one
  touching some is sampled on a 3 × 3 grid, and if that finds two
  materials, on `subpixel` × `subpixel` points, each weighed by its share
  of the cell. Along an axis where the point is a node, each half of the
  dual cell gets half the samples: objects' edges are mesh lines, so a
  face on a node splits its dual cell exactly however unequal the halves
  of a graded mesh are.
- E_y and H_y, along the interfaces, take the mean ε (μ). In-plane
  components take the anisotropic average along the interface's normal
  n, estimated from the samples: 1/ε = (u·n)² ⟨1/ε⟩ + (1 − (u·n)²)/⟨ε⟩
  for a component along u. Conductivities take the mean.
- A perfect conductor holds E = 0 where an E component's point is inside
  it; elsewhere its samples are left out of the average. Its walls are
  [conformal](../design/fdtd-2d-conductors.md): an H_y cell the wall cuts
  steps by the open lengths of its edges over its open area, and an H_x
  or H_z edge it cuts takes E_y's difference to the wall over the
  distance to it. An E_y node the wall passes so near that this distance
  would have to be floored for the time step is held at 0, and the edges
  into it reach to the wall beyond it; the remaining distances are
  floored where needed. With
  `subpixel` at 1 the walls are a staircase.
- A lossy metal is a perfect conductor whose walls carry its surface
  impedance, fitted as in 1D, on the cut H points; its balance row is
  what the walls take. A wall may not cut a varying, dispersive or
  nonlinear material's point.
- Outside the extent the material at its edge continues into the PML.
- A component along x sees ε_xx, μ_xx and their conductivities, one
  along y the yy entries, one along z the zz ones (diagonal
  [anisotropy](../project/materials.md#anisotropy)).
- Properties that vary in space only (`$x`, `$z`, no `$t`) are evaluated
  once at each sample and averaged as constant ones are, so a graded
  region costs nothing per step.

### General points

A component whose dual cell reaches a material that varies in time, is
dispersive (terms, a loss tangent, a table) or is nonlinear takes the
[1D FDTD's](fdtd-1d.md) general update instead: D (or B) is advanced and
E (or H) recovered from it, with the terms' polarizations, so D and B
stay continuous when ε or μ jumps. The fixed update steps every point;
then each general point is stepped again from the field it had and the
curl at it. Where several materials meet, a general point takes each by
the share of its dual cell's samples it fills, terms weighted and ε, μ
and σ averaged arithmetically; the harmonic average along the normal is
for constant materials only. H points are general only for magnetic
terms or μ, σ_m varying in time.

Nonlinear materials take P = ε₀(χ⁽²⁾E² + χ⁽³⁾|E|²E) per component: E_y
alone in TE_y, as in 1D; in TM_y, |E|² of E_x adds the square of E_z
averaged over its four neighbors, and likewise for E_z. A run that steps
both systems refuses nonlinear materials, since |E| would couple them.

General materials may not reach an open face (the PML continues each
material outward, which only constant, linear, non-dispersive ones
survive) or lie on or outside the plane waves' total-field box: pad the
open faces with a constant material, more than two cells deep.

On a dielectric cylinder (ε_r = 4, radius 10 mm, 3 GHz) the field matches
the 2D Mie series within 0.69 %, 0.14 % and 0.064 % at 10, 20 and 40 cells
per wavelength with averaging; staircased it stays near 1.5 % until the
cylinder happens to fit the cells.

## Time step

0.95 of the stability limit, from the largest Gershgorin row sum of each
system's update operator with its materials, cells and PML. On a uniform
grid in vacuum that is the 2D Courant limit. A general point counts with
the smallest ε (μ) its materials reach over space, the run's time and the
axes, and the step also stays below the highest natural frequency of
their terms. During the run a general point checks that its values stay
where the step holds, and stops the run saying where if not.

## Stopping

As the [1D FDTD's](fdtd-1d.md#stopping): the energy decay ends at its
level, measured against the energy's peak or, with a plane wave, against
what is left once the wave has crossed the domain; at settled
extrapolated spectra; or at its time limit. The duration ends at its
time. A run that ends with more than −40 dB of its peak
energy left, not extrapolated, warns that its spectra are of a truncated
signal, and the Results page shows the job's warnings above its results.

## Boundaries

| Boundary | Implementation |
|---|---|
| `open` | `pml_cells` cells of convolutional PML (cubic σ, a stretch κ rising cubically to 15, a frequency shift of a tenth of the lowest frequency of interest), backed by an electric wall |
| `electric` | Tangential E = 0 on the face |
| `magnetic` | Tangential H = 0 on the face |
| `periodic` | The grid wraps around; with a plane wave crossing it at an angle, with the wave's phase across the period (Bloch) |

What comes back from the PML of a plane wave at 0°, 30° and 60° stays
below 10⁻⁶ of the incident field.

## Plane waves

A plane wave's direction must lie in the x–z plane (φ of 0° or 180°) and
enter through open faces. It enters through a **total-field/scattered-
field box** two cells inside every open face, unbounded along walls and
periodic axes. The incident field on the box comes from a 1D grid along
the wave's direction whose spacing is chosen so its phase velocity at the
center of the frequencies of interest matches the 2D grid's along that
direction; it starts where the wave reaches the extent's first corner and
ends in a matched layer. That corner is where the signal's phase is
referred to.

The box's edges must lie in one constant, isotropic, linear and
non-dispersive dielectric: pad the open faces with one such material,
more than two cells deep.

### Across periodic faces

A plane wave that crosses periodic faces at an angle makes the run
[Bloch-periodic](../design/fdtd-2d-bloch.md): the wave's wavenumber along
the faces is kept at its value at the center of the frequencies of
interest, so at frequency f it crosses at sin θ(f) = sin θ · f_c / f, and
below f_c sin θ it does not propagate. The run warns when the angle moves
more than a degree over the band; for a fixed angle, run one job per
angle or a narrow band. The field is complex, stepped as two real field
sets joined where the faces wrap: such a run costs twice as much, its
probes' time signals and field snapshots show the real part, and its
spectra, S-parameters and energy balance are the complex field's.

- Plane waves driven together must share their direction.
- Waveguide ports, nonlinear materials and extrapolation are not
  available in Bloch runs.
- Its incident wave comes from a 1D grid along the open faces' normal
  that carries the wavenumber along the faces, so it keeps in step with
  the 2D grid at every frequency, and its PML takes a small matched loss
  that keeps fields guided below the cutoff from growing in it.
- A structure that guides waves along the faces below the cutoff (a
  slab, a grating) holds them for good, as it should at a fixed
  wavenumber: the energy may not decay to the stop level, and near the
  cutoff their ringing leaks into the spectra. Keep the signal's band
  well above f_c sin θ.

## Elements, discrete ports and sources

Each is an [edge](../design/fdtd-2d-elements.md): without an `end`, one
Eᵧ through its position (TE_y), a line along y; with one, the chain of Eₓ
or E_z from its position to its end along a mesh line (TM_y), a strip
along y. The 1D solver's elements step it as they step a 1D sheet, by the
trapezoidal rule and stable for any values: RLC values and Touchstone
admittances hold for 1 m of line or strip, and diodes, circuits and
sources are arrays of their pitch along y. A discrete port's S-parameters
are referred to its impedance, its waves in √(W/m).

- An edge may not reach into a perfect conductor or onto an electric
  wall, nor meet a time-varying, dispersive or nonlinear material, nor
  share a component with another edge.
- Bloch-periodic runs refuse them.
- Their heat, energy and modulation enter the energy balance, per metre
  along y.

## Ports

A [waveguide port](../project/excitations.md#in-2d) solves the modes of
its line, the row of nodes on its face (its region's, if it has one),
with the grid's own operators: E_y on nodes for TE_y, H_y on cells for
TM_y, electric walls at the line's open ends and periodic where the face's
neighbors are periodic. So the modes are the discrete grid's exact modes:
a straight guide passes them without reflection, and their β is what the
grid propagates, not the continuum's.

- **Launch**: the listed mode's profile at `port_mode_frequency`, driven
  through a total-field/scattered-field line two cells inside the face,
  from a 1D grid whose phase speed matches the mode's.
- **Measure**: a line three cells inside, where E and H along the face
  are taken against `port_mode_samples` profiles across the band. At each
  frequency the overlaps are interpolated between them and normalized
  exactly, so a mode whose shape changes with frequency, or that cuts
  off, is still measured as itself. One sample uses the launch profile
  everywhere.
- Each mode carries 1 W/m at the signal's peak; S-parameters are referred
  to those unit-power modes, and `reference_plane` shifts them by β(f)·d.
- A `tm_y` mode's voltage path sums E along the line's cells between its
  snapped ends: Z(f) = V² for 1 m of y, from the profile at each
  frequency, and the mode is turned so that V is positive
  ([line impedance](../project/excitations.md#line-impedance)). S is then
  referred to Z(f), or renormalized to `reference_impedance`. A
  parallel-plate line has η₀ d within 0.5 %.
  Below a mode's cutoff they are 0 and the S-matrix lists the cutoff.
- The structure must not change between the face and the measuring line,
  and the face must have no conductivity there; ports in dispersive,
  varying or nonlinear media are refused.
- **Warnings**: a port whose line guides modes it does not list; a mode
  with more than 1 % of its power at the line's walls; a cutoff inside
  the band, where a closed guide rings.
- The `ports` diagnostic gives each listed mode's profile (E and H along
  the line), cutoff, wave impedance, and β and effective index over
  frequency; with a path also its `line_impedance` over frequency and at
  the mode frequency.
- `POST /api/jobs/port-modes` answers, without running, each port's
  first modes of both systems at the mode frequency: effective index
  (0 where one does not propagate), cutoff, and E and H along the line;
  for a listed mode with a path, `{id}.{mode}.voltage` and
  `.line_impedance`.
  The setup form's Ports group shows them, with a field plot, adds a
  mode to its port in a click, and gives each listed mode's Z and V
  from its path.

Tests: the modes of a parallel-plate line and of a dielectric slab
against their closed forms, a periodic cell's Floquet pair, the TE and
TM modes of a slab guide passing it with |S₁₁| below 10⁻³ and the solved
phase, a parallel-plate line's TE mode cut off below its cutoff, a step
between two slab widths whose listed modes, other modes and radiation
add up to the incident power within 1 %, reference planes moved 5 mm in
at each end of a 70 mm guide matching a 60 mm guide within 5·10⁻³, a
Bragg mirror in a periodic cell against its layers' transfer matrices
(within 0.019 at 60 cells per wavelength and 0.0073 at 120, at the steep
band edges), and a ring resonator beside a bus, whose |S₂₁| dips sit at
the resonances a probe in the ring rings with (within 0.2 %), as wide as
their decay says (within 10 %), a free spectral range apart that the
bus's group index gives to within 10 % (the bend lengthens the path).

## Outputs

- **Probes** interpolate each component bilinearly from its own lattice
  at the probe's point, using only the lattice points of the sample's
  own material where it has some, as in
  [3D](fdtd-3d.md#probes-and-monitors): the normal field jumps across an
  interface, and inside a perfect conductor every field is 0. Outside the
  total-field box they add the incident field, so probes and monitors
  always see the total field.
- **Monitors** take the extent's nodes inside their region, x first; a
  region thinner than a cell takes the nearest line of nodes.
- **Voltages** sum E_x and E_z on the edges of their path, each with its
  length, and **currents** H_x and H_z on the dual edges around their
  loop, each read where Yee puts it, with nothing interpolated; outside
  the total-field box each adds the incident field. The CPU and the GPU
  read them through the same taps. In the tests a path across a discrete
  port reads its voltage √R (a + b) to 10⁻¹⁵; a loop in vacuum under a
  plane wave carries jωε₀ ∫E_y dA over its nodes within 0.3 %, the
  grid's dispersion; and a loop around a conducting rod the series'
  ∮H·dl within 1.8 % from 2 to 9 GHz.
- Frequency and time monitors, and probes' spectra, work as in the
  [1D FDTD](fdtd-1d.md#outputs). Power and energy densities are per meter
  along y (W/m, J/m).
- General points give their own D and B, and the polarization of their
  terms, so energy and loss densities include the polarization currents.
- The energy-decay stop and the `energy` diagnostic count general points
  with their present ε and μ, and nonlinear points' stored energy. A run
  whose materials pump energy in may not decay and stops at its limit.
- The `energy` diagnostic gives the energy per meter in the extent over
  time.
- **Energy balance** ([design](../design/fdtd-2d-energy-balance.md)): the
  Poynting flux through a contour one cell inside the open faces gives
  each face's and each port's power; lossy materials give what they
  absorb. A port's `other_modes` row is its flux less its listed modes'
  power. With a plane wave, `scattered` is the scattered field's power
  out of the contour and `intensity` the wave's, so the scattering,
  absorption and extinction cross sections (widths, per meter along y)
  follow; a face's row is the total field's flux plus the incident power
  entering through it, so in an open domain a side face can be negative
  where the scattered wave interferes with the incident one. A port's
  incident power is what its launch puts in, measured by the flux across
  the port inside the launch, so what the profile launches beyond the
  listed mode is counted.
- **Port signals** are each port's incident wave and the outgoing wave of
  the profile at the mode frequency, every step.
- **Far fields** transform a contour one cell inside the open faces, or
  on a region's sides: E_y and the mean of the tangential H either side
  on nodes, the tangential E and the mean of H_y on cells, both systems
  at once ([design](../design/far-fields.md)). The pattern runs around
  the x–z plane, per meter along y; a plane wave's gives the scattering
  width, within 2 % of a conducting cylinder's series.
- **Extrapolation** keeps, besides the ports' outgoing waves and the
  probes, every mode profile's overlaps, so the S-parameters of ports
  that measure with several profiles are completed too. Field monitors
  and the energy balance keep what they had at the stop and say so.
- The `materials` diagnostic gives, per field component on its own
  lattice with the PML, the relative ε (μ) and conductivity at t = 0
  (averaged where materials meet), whether the point is held at 0 in a
  conductor, and whether it is general.

## Surface currents

Surface current and charge monitors ([outputs](../project/outputs.md#field-monitor))
cut each object's outline into pieces about a local cell long, and keep
those with a conductor on one side and not the other, as the objects'
order resolves them, each once
([design](../design/surface-currents.md#in-2d)). Pieces on the domain's
own boundary, as a sheet across a periodic cell, are left out.

Each piece samples at its point on the true outline, moved out along its
normal by half the local step, where Yee puts H on a grid-aligned wall.
Each component is bilinear over its own lattice points on the outer
side. The outline's curvature κ carries the samples back to the surface:
tangential H by (1 + κ d), normal D by (1 + κ d). The values are per
meter along y.

The tests:

- a conducting sheet across a periodic cell under a normal plane wave
  carries 2 n × H_inc on its lit side within 0.05 % in either
  polarization, and nothing behind;
- a conducting rod of 10 mm at 3 GHz against the series: J_s within
  2.4 % of its peak with E along the rod and 0.4 % with H along it, and
  ρ_s within 1.8 %;
- the GPU solver gives the CPU's values within 10⁻⁶ on a rod.

## Checks

Against analytic results, in both systems:

- A resistor and a capacitor across a parallel-plate line load it as a
  shunt on its line model, |S| within 0.5 %, the balance closing within
  0.5 %; a discrete port across it sees both halves within 0.01; a row of
  line resistors along y acts as a resistive sheet within 0.005; voltage
  and current sources launch V/d and I Z₀/(2d) within 2 %.
- A slab, εr 4, at 20° in a Bloch-periodic cell reflects and transmits as
  the Fresnel slab at each frequency's own angle, within 0.008.
- A lossless grating whose −1 order opens in the band balances its power
  within 0.3 %; a slab guiding below the cutoff runs 10⁵ steps without
  growing.

At normal incidence in a periodic cell:

- Lorentz and Drude slabs reflect and transmit as the slab formula with
  ε(ω) says, within 1.5 % at 3, 5 and 8 GHz (60 cells per wavelength).
- ε_r jumping from 1 to 4 while a pulse is inside splits it into 0.375
  forward and 0.125 backward, as D and B continuity say, within 1 %.
- A uniaxial slab gives TE_y its ε_yy and TM_y its ε_xx.
- χ⁽²⁾ and χ⁽³⁾ slabs generate harmonics as the weak-field solution says,
  within 1 %.
- A Lorentz slab's loss density is ½ωε₀(−Im ε)|E|² within 2 %.
- A graded slab runs alike as fixed points and as general ones.
