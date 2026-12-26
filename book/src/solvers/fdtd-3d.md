# 3D FDTD

`fdtd_3d` solves Maxwell's equations by finite differences in the time
domain on a graded rectilinear Yee grid in x, y and z, for
[3D projects](../design/project-3d.md). It is a program of its own,
`odezva-fdtd-3d`, that the job service starts per job
([design](../design/fdtd-3d.md)).

This is the last of five phases. It takes materials averaged where they
meet and anisotropic along the axes, that may vary in space and time, be
dispersive (Debye, Lorentz, Drude, loss tangents, tables) or nonlinear
(χ⁽²⁾, χ⁽³⁾), and magnetized ferrites (on the CPU); perfect conductors and lossy metals with conformal walls,
every boundary with a convolutional PML on open faces, plane waves at
any angle, Bloch-periodic cells for plane waves crossing periodic faces
at an angle, waveguide ports with S-parameters and port signals, lumped
elements, diodes, Touchstone blocks of one port or more, circuits, discrete ports and voltage
and current sources on paths of edges, probes, field monitors at
frequencies and at times, surface current and charge, voltages and
currents, far fields, the energy balance, and the
energy-decay and duration stops with extrapolation. Current densities and
field sources are not taken yet; a run that needs them fails and names
the excitation.

The GUI draws 3D projects in a 3D view and edits them in its forms.

## Settings

| Setting | Group | Values | Default |
|---|---|---|---|
| `cells_per_wavelength` | Mesh | a positive number: cells per shortest wavelength in each material | 15 |
| `min_cell_size` | Mesh | a length: no cell is smaller; faces closer together merge | 0.01 mm |
| `max_grading` | Mesh | 1 to 4: how much larger a cell may be than its neighbor | 1.5 |
| `max_cell_far` | Mesh | 1 to 10: how many times larger cells may be outside the model's box (in the padding) | 1 |
| `min_cell_fraction` | Mesh | a number ≥ 0: no cell smaller than the largest cell near the model over this; 0 off | 0 |
| `edge_refinement` | Mesh | a number ≥ 0: cells around conductors', sheets' and wires' faces are the largest cell near the model over this; 0 off | 0 |
| `edge_cells` | Mesh | a number ≥ 0: refined cells reaching out on each side of a metal face | 3 |
| `cells_per_radius` | Mesh | a number ≥ 0: cells across the smallest radius of each curved solid; 0 leaves curves to the wavelength | 4 |
| `thin_cylinders` | Mesh | 0 to 0.36: a straight metal cylinder along an axis, such as a via's barrel, whose radius is below this share of the cell its surroundings ask for runs as a thin wire, with no fine cells across it; 0 meshes every cylinder | 0.3 |
| `sheet_cells` | Mesh | a number ≥ 0: along a metal sheet's or flat conductor's normal, cells near it no larger than its narrowest width over this; 0 off | 2 |
| `thin_layers` | Mesh | a number ≥ 0: a dielectric box thinner along an axis than this share of the cells around it gets no lines along it and is averaged into them; 0 meshes every layer | 0.5 |
| `subpixel` | Mesh | 1 to 16: samples per axis over a dual cell where materials meet; 1 staircases | 4 |
| `pml_cells` | Boundaries | 4 to 100: cells of CPML outside each open face | 12 |
| `subgrid` | Subgridding | `auto`: a fine box in a coarse grid where its points and the grid's come to under 70 % of the full mesh's; `on`: wherever the model allows it; `off`: the full mesh ([Subgridding](#subgridding)) | `auto` |
| `subgrid_ratio` | Subgridding | 2 to 5: up to how many fine cells a coarse cell groups per axis around the model's fine box | 3 |
| `subgrid_margin` | Subgridding | 0 to 10: how far the fine box reaches past the model, in the background's cells | 2 |
| `subgrid_steps` | Subgridding | `shared`: both grids at the fine box's step; `local`: the coarse grid at its own, with a solve on the box's surface each step that keeps the energy ([design](../design/fdtd-3d-subgridding.md#phase-4-in-the-cpu-solver)); about twice as fast in a large domain, a little slower in a small one | `local` |
| `stop` | Stop | `energy_decay` or `duration` | `energy_decay` |
| `level_db` | Stop | negative dB: the energy decay that stops a run, against the peak or, with a plane wave, what is left once it has crossed the domain | −40 |
| `extrapolate` | Stop | `off` or `on`, when `stop` is `energy_decay`: stop once the spectra, completed from the modes their signals ring with, settle | `off` |
| `extrapolation_db` | Stop | a number below 0, in dB, with `extrapolate` on: how little the completed spectra may still change between checks | −40 |
| `time_limit` | Stop | `automatic` or `set`, when `stop` is `energy_decay`: when a run whose energy has not decayed ends | `automatic` |
| `max_time` | Stop | a time above 0, when `time_limit` is `set` | 100 ns |
| `duration` | Stop | a time, for `duration` | 10 ns |
| `frequency_points` | Results | frequencies of probe spectra over the frequencies of interest | 1001 |
| `balance_points` | Results | 1 to 1001: most frequencies the energy balance takes, every k-th of the frequency points | 21 |
| `fourier_sampling` | Results | `auto` (four samples per period of the highest frequency), `every_step` or `every` | `auto` |
| `fourier_every` | Results | steps between samples, for `every` | 4 |
| `port_mode_frequency` | Ports | where ports solve the modes they launch and number them; 0 takes the middle of the frequencies of interest | 0 |
| `port_mode_samples` | Ports | 1 to 16: frequencies across the band at which ports measure each mode with its profile there | 5 |
| `precision` | Performance | `double` or `single`: the precision the fields are kept and stepped in | `double` |
| `threads` | Performance | 0 picks one per 16 384 points, at most half the hardware threads | 0 |

## Fields

All six components live on the Yee grid: E along an axis sits between
nodes along that axis and on nodes along the other two, H the other way
round; E at whole steps, H half a step later. The six are one flat array,
each point's update reads its coefficients from a table of distinct
pairs by its index, and ψ of the PML is stored only inside the PML
slabs: the layout a GPU kernel reads. Threads step stretches of z
planes.

## Mesh

The mesher is `rectilinear_3d`, whose settings are the Mesh group's;
`POST /api/jobs/mesh` gives its mesh without running.

1. **Breakpoints** along each axis at every object's bounding box,
   merged when closer than `min_cell_size`, the first kept; an
   element's, port's or monitor path's end is always kept, and geometry
   that close to it gives way. A dielectric box (not
   rotated, not beveled) thinner along an axis than `thin_layers` of the
   cell the targets allow at its middle puts none along it: a 50 µm film
   under a board's traces would otherwise make 50 µm cells, and the time
   step with them. The cells it crosses take it exactly (see
   [Materials](#materials)).
2. Each material asks for cells no longer than its shortest wavelength
   over `cells_per_wavelength` across its bounding box; the background
   asks for it everywhere: inside the model's box (every object, sheet
   and wire); outside it, in the padding, `max_cell_far` times larger.
   `min_cell_fraction` raises `min_cell_size` to that largest cell over
   it.
3. With `edge_refinement`, each face of a perfect conductor (its
   operands' too), sheet and wire asks for cells of the largest cell
   over `edge_refinement`, `edge_cells` of them on each side: along each
   axis, which refines its edges and corners as well.
4. Along the normal of each metal sheet, or of a conductor flatter than
   its narrowest width over `sheet_cells`, cells within `edge_cells` of
   them on each side of it are no larger than that width over
   `sheet_cells`: a trace's fringing fields change over its width, and
   without it only the wavelength would refine the cells beside a board
   in air.
5. Each curved solid (sphere, ellipsoid, cylinder, cone, torus, an
   extrusion of an ellipse or ring), also inside booleans and beveled
   ones, asks for cells no longer than its smallest radius over
   `cells_per_radius` across its bounding box, along the axes it curves
   across: not along a cylinder's or a straight extrusion's axis. A
   straight metal cylinder along an axis whose radius is below
   `thin_cylinders` of the cell the material around its middle asks for
   (a via's barrel in its substrate) asks for nothing: it runs as a thin
   wire on a line through its axis, its radius setting its inductance
   ([wires](../project/geometry.md#sheets-and-wires)), and the run notes
   it. Where the cells beside it come out under e times its radius, or
   more than 3:1 across it, it is meshed as a solid after all. It keeps no surface currents of its own.
6. Cells grade by `max_grading` at most between neighbors, away from
   the refined regions and from cells two close breakpoints make small,
   such as a thin substrate's.
7. Open faces add `pml_cells` cells the size of the last one.

The time step is 0.95 of the 3D Courant limit on the smallest cells of
each axis, for the fastest material.

The mesh answer gives `dt`, `courant`, `nodes`, `cells` and
`max_frequency`; per axis `lines_<axis>`, `extent_<axis>_start` and
`_end`, and the arrays `<axis>` (nodes), `cell_<axis>` (cell centers),
`cell_size_<axis>` and `cells_per_wavelength_<axis>`. Each cell counts
the shortest wavelength in its own material over its longest side, and
`cells_per_wavelength_<axis>` gives each slab of cells across that axis
by its worst cell (the largest finite number where a slab holds no wave:
only conductor, or PML); `fewest_cells_per_wavelength` is the fewest of
any cell in the extent, conductors not counted. `cell_materials` gives
each cell's material id, at its center, as runs of `[id, count, …]`
with x fastest, then y, then z: what the GUI's mesh view fills.

With subgridding these describe the fine box, and the answer adds the
coarse grid around it: `coarse_cells`, per axis
`coarse_extent_<axis>_start` and `_end`, and the arrays `coarse_<axis>`.
Boxes add `box_points` and `boxes`, per box its level (1 in the fine
box, 2 in a box) and its line counts along x, y and z, parents before
their boxes; `box_<axis>` holds their lines and `box_materials` their
cells' materials as `cell_materials` does, one box after another. The
mesh shows boxes as a run of `fdtd_3d` builds them; a `fdtd_3d_gpu`
setup's mesh has none, as its runs do: the coarse grid and the fine box
only. The GUI's mesh plane steps through every grid's
lines: the coarse grid fainter, each box's lines and section over its
parent's.

## Materials

Each component takes its material at its own point and, where its dual
cell holds more than one, averages ε (μ for H) over `subpixel`³ samples:
harmonically across the interface and arithmetically along it, weighted
by how far the component points across it. A face of a box (not
rotated) that lies between mesh lines, such as a thin layer's, splits the
samples along its axis, `subpixel` on each side of it weighted by their
lengths, so a layer far thinner than the cell takes its exact share.

Conductors' walls lie where the geometry puts them: an H whose cell face
a conductor cuts takes its update from the face's open part, so curved
and slanted walls converge instead of moving by up to a cell. With
`subpixel` at 1 they are a staircase: a tangential E whose edge lies
wholly in conductors, ends included, is held at 0, so that every held
edge joins nodes that carry the conductor's charge. The conformal walls
keep the update's energy, and a waveguide port solves its modes on the
same walls, so a conformal guide meets its ports without reflecting. A
lossy metal is a perfect conductor whose
walls carry its surface impedance, valid while its skin depth is small
against the metal; its σ and μ_r must be constant.

A material that varies in space only is read at each point and averaged
as a constant one. Points that reach a material that varies in time, is
dispersive or is nonlinear take the general update of the 1D and 2D
solvers: each advances D (or B) with its poles and recovers E (or H)
from it, every step. They cost far more than the fixed update, so a
large dispersive object slows a run; `fdtd_3d_gpu` steps only materials
that vary in space.

A magnetized ferrite's H points carry its magnetization, which turns
about the bias and reaches the other H components through their four
nearest points; they step together after the H update, by a few
fixed-point iterations of the trapezoid rule ([design](../design/ferrites.md)).
`fdtd_3d_gpu` refuses ferrites.

## Plane waves

Plane waves enter through a total-field box two cells inside the open
faces, at any angle; along a face that is not open the box reaches the
wall. The incident field comes from a 1D grid along the direction of
travel, spaced so that its phase velocity matches the 3D grid's along the
wave. A wave must enter through open faces, and the box must lie in the
background. Samples outside the box add the incident field back, so
probes and monitors read the total field everywhere.

### Across periodic faces

A plane wave that crosses periodic faces at an angle makes the run
Bloch-periodic, as in 2D ([solver](fdtd-2d.md#across-periodic-faces),
[design](../design/fdtd-3d.md#phase-5-bloch-periodic-cells)): its
wavenumber along the faces is kept at the center of the frequencies of
interest, so at f it crosses at sin θ(f) = sin θ · f_c / f, and the run
warns when that angle moves more than a degree over the band. The field
is complex, stepped as two real field sets that meet where the faces
wrap: the run costs twice as much, time signals and snapshots show the
real part, and spectra and the energy balance are the complex field's.

- The wave enters through the one pair of open faces; the other faces
  are periodic or walls. Plane waves driven together share their
  direction.
- Waveguide ports, elements, discrete ports and sources and nonlinear
  materials are not available in Bloch runs. `fdtd_3d_gpu` steps Bloch
  runs too ([solver](fdtd-3d-gpu.md)).
- To hold the angle closer, split the job by band (the Run menu's
  **Split by frequency**, `run_setup`'s `split_by: "band"`): each part
  solves a slice of the frequency points with its own center, on the
  whole band's mesh, and the split job joins the spectra
  ([design](../design/split-jobs.md#band-parts)). Three slices of 4–9 GHz
  at 20° each span at most 7°, where the whole band spans 19°.
- In the tests a slab of εr 4 at 20°, φ = 30°, reflects and transmits as
  Fresnel says at each frequency's angle within 0.015 at 45 cells per
  wavelength, the same as the slab at normal incidence on that mesh;
  φ = 0° and 30° give the same result.

## Probes and monitors

Probes and monitor nodes interpolate each component trilinearly from its
own points of the staggered grid, within the material of the sample:
each grid point belongs to a material (an E that a conductor cuts to the
material of its open part), and a sample uses only the points of its own
where it has some, weighted again to sum to 1. Across an interface the
normal field jumps (εE is continuous), so an average of both sides would
be neither; and an E held at 0 inside a conductor would pull the field
beside the surface down, or a cut edge's open field would leak into the
nodes inside. A sample on a perfect conductor's surface belongs to the
side outside it, where its field is; inside one, every field is 0.
Monitors record each node's material as `grid.materials`.

A **voltage** sums E on the edges of its path, along x, then y, then z,
each times its length; a **current** sums H on the dual edges around its
rectangle, in the plane of cell centers nearest it. Each value is read
where Yee puts it, with nothing interpolated, so I is exactly the
current the update's Ampère's law puts through the loop. The GPU reads
them through the same taps. In the tests a coaxial line of 3 and 10 mm
gives |V / I| = 60 ln(10/3) Ω within 0.25 % at 40 cells per wavelength,
the current lagging the voltage by the 1.9 ps the wave takes over the
half cell between the path's plane and the loop's, and the GPU the CPU's
values within 10⁻³.

## Surface currents

Surface current and charge monitors ([outputs](../project/outputs.md#field-monitor))
lay triangles about a local cell across over every solid's faces, from
its shape and transform, and keep those with a conductor on one side and
not the other, as the objects' order resolves them, each surface once
([design](../design/surface-currents.md)). Faces on the domain's own
boundary, as a plate across a periodic cell, are left out.

Each triangle samples H (or D = εE) at its point on the true surface,
moved out along its normal by half the local step, d = ½ Σ |nᵢ| Δᵢ: on a
face along grid lines, the H beside it where Yee puts it. Each component
is trilinear over its own lattice points on the outer side that the
walls leave open, reweighted. On a curved face, the field read d out is
carried back to the surface by the face's shape operator S: tangential H
by (I + d S), normal D by (1 + d tr S), first order in d and exact for
a wire or a bore; without it a wire 2.4 cells in radius read 17 % low.
Outside a plane wave's total-field box the incident field is added.

The tests:

- a perfectly conducting plate, 10 mm thick or a tenth of a cell, under a
  normal plane wave carries 2 n × H_inc on its lit face within 0.07 %, and
  nothing behind;
- a coaxial line: I = c Q′ from J_s and ρ_s within 0.1 % on both
  conductors, and the outer carries the inner's opposite within 3 % at
  40 cells per wavelength (1.5 % at 80, the mesh's error);
- a lossy metal plate: Re(Z_s) |J_s|² / 2 over its face matches the
  energy balance's metal loss within 10⁻⁴;
- a metal block with a vacuum box inside and a dielectric on top gives
  its outside and the cavity's walls, once each, normals out of the metal;
- the GPU solver gives the CPU's values within 10⁻³.

## Ports

A waveguide port ([excitations](../project/excitations.md#in-3d)) takes
the modes of the grid's own plane three cells inside its face, across
its region or the whole face ([design](../design/fdtd-3d-ports.md)):

1. **The modes** solve the grid's vector eigenproblem for the transverse
   E on that plane at `port_mode_frequency`, by shift-and-invert Arnoldi
   on a banded LU, largest effective index first. Electric walls close
   the plane at its region's edges and at open faces; magnetic and
   periodic faces close it as they are. Degenerate modes are turned so
   that the first has its mean E along the face's first tangent axis
   and the next along the second; `tem` takes the combination of mode
   1's set whose E points along its angle. In a closed box no TEM mode
   has a mean E, so a `tem` mode of a degenerate set (two conductors in
   one shield) takes the combination its voltage path sees most, apart
   from the port's modes listed before it, and one without a path is
   refused.
2. **Launching**: a listed mode enters through a total-field/scattered-
   field plane two cells inside the face, its profile at the mode
   frequency times a 1D wave whose wavenumber is the mode's there; 1 W
   at the signal's peak.
3. **Measuring**: every listed mode is measured on its plane, E on it
   and H on the cell planes either side, against its shape at
   `port_mode_samples` frequencies across the band (Chebyshev nodes,
   above its cutoff), each with the factors that make it unit power.
   The mode is followed across the band by its overlap with the launched
   profile, not by number.
4. **Checks**: the face must be open and the structure the same from the
   face to the measuring plane; conducting, varying, dispersive and
   nonlinear materials there are refused.
   The run warns when a mode cuts off inside the band, when more modes
   carry power than the port lists, and when a mode reaches the walls a
   region puts around it. A region drawn on a guide's inner surface
   takes the guide's walls as its own: it moves out to the grid's held
   line, up to three nodes, so a horn's feed may end on its port. A
   20 × 10 mm guide of metal walls in an open domain, ported at both
   ends over its opening, reflects below 3·10⁻³ and transmits above
   0.998, its balance within 1 %, staircased or conformal.

A guided mode's plane waves meet the PML at an angle, where 12 cells of
a coarse grid reflect about 1 %; `pml_cells` of 24 brings that below
10⁻⁴. Probes between a port's face and its launch plane read only the
scattered field.

`POST /api/jobs/port-modes` answers, without running, each port's first
modes at the mode frequency, four past the highest it lists: effective
index (0 where one does not propagate), cutoff, and the tangential E of
unit power on the plane's nodes (`e_u` and `e_v`, `[mode, u, v]`, along
the face's tangent axes named by `axes`). The setup form's Ports group
lists them, draws a mode's |E_t| across the plane, adds a mode to its
port in a click, and gives each listed mode's Z, V and I from its path
or loop.

**Line impedance**: a mode's voltage path sums E along its edges on the
measuring plane, and its current loop sums H along the dual edges around
it, from the mode's unit-power profile at each sample frequency, so
Z(f) follows a dispersive line; between samples it is interpolated as κ²
is. The launch and the basis are turned so that V (or, alone, I) is
positive. On one mesh a TEM line's V·I is its 1 W exactly, so V/I and
|V|²/2P agree. The survey gives each listed mode's `{id}.{mode}.voltage`,
`.current` and `.line_impedance` at the mode frequency. A coaxial line, 3
in 10 mm, has 60 ln(10/3) Ω within 0.7 % by each definition, and against
50 Ω the S of a line section within 3·10⁻³.

**Port signals** are the time series of each listed mode's incident and
outgoing waves, a and b of its profile at the mode frequency, as in 2D
([outputs](../project/outputs.md#port-signals)).

## Elements, discrete ports and sources

Each spans a path of the grid's edges from its position to its end,
along x, then y, then z ([elements](../project/elements.md#in-3d)). The
mesher puts mesh lines through both ends; the path's middle edge holds
the device and the others hold E at 0, a perfect wire. A middle edge
the grid holds at 0 or a wall cuts passes the device to the free edge
nearest it, so a part from pad center to pad center feeds across the
gap whichever pad has more mesh lines. The device is the
2D solver's, on one edge: the shared element engine steps it as a sheet
of E = V/s against its J = I/s, s its pitch or 1 m, and its current I
enters that edge's E as −b I/A, A the dual cell's face across the edge.
Elements share none of their edges, and a run refuses a device on an
edge the grid holds at 0 or one a conductor's wall cuts.

A discrete port's S-parameters are its own power waves,
b = (V − V_s/2)/√R, referred to the path; its resistance and what an
element dissipates are their rows of the energy balance. In the tests a
port across a strip line of impedance η₀ sees both halves to 2·10⁻³ in
S₁₁, a resistor and a capacitor across the line load a port as the
transmission line's formula says to 3·10⁻³, and two dipoles couple
reciprocally, |S₂₁ − S₁₂| below 10⁻³ with a coupling above 0.05.

## Stopping

As the [1D FDTD's](fdtd-1d.md#stopping): the energy decay ends at its
level, measured against the energy's peak or, with a plane wave, against
what is left once the wave has crossed the domain; at settled
extrapolated spectra ([design](../design/extrapolation.md)); or at its
time limit. The duration ends at its time. A run that ends with more
than −40 dB of its peak energy left, not extrapolated, warns that its
spectra are of a truncated signal.

Extrapolation completes the S-parameters, port signals' spectra and
probe spectra from the modes their signals ring with. Field monitors at
frequencies, far fields and the energy balance need the whole field:
they keep what they had at the stop and say so. Runs with nonlinear or
time-varying materials, and Bloch-periodic runs, are not extrapolated
and say why. On the GPU a batch ends at each check, so the fields and
their energy are there if the run stops. A cavity of εr 60 in a guide
(the test) stops after 35 % of the steps of a run to −100 dB, its S
within 4·10⁻⁵, on the CPU and the GPU alike.

## Energy balance

The balance measures the Poynting flux through a closed surface one cell
inside every open face, as the 2D FDTD does on its contour
([design](../design/fdtd-2d-energy-balance.md)): tangential E on a node
plane against the mean of the tangential H in the cells either side,
each term weighing its share of the face. The surfaces meet at the
domain's edges; walls and periodic faces close it where they bound it. A
port's stretch of its face is its own (`ports`, and `other_modes` for
what leaves it in modes it does not list), and what a driving port puts
in is its flux across the port past its launch plus what leaves through
its stretch. Lossy materials absorb at each of their points, split
between the materials of the dual cell; a lossy metal's walls absorb
their surface field against the H beside them, over each wall's area.
Totals over the run count the energy left in the domain as the stop
does.

Each lossy point transforms at every balance frequency, so a large lossy
volume takes `balance_points` × 3 complex values per point. A port's
launch is a 1D wave matched to the mode's phase at the mode frequency;
away from it the launch sends a little back out through its own face,
which its `other_modes` row shows (up to 4 % of the incident power near
cutoff in the tests) and its incident power includes.

## Far fields

A far field takes its surface one cell inside the open faces, where the
balance measures, or on a region's faces, and transforms it as the
[design](../design/far-fields.md) says: tangential E on the node planes
and the mean of the H either side, each term its share of the face, the
incident wave taken off inside the total-field box. Faces on walls give
way to images; periodic faces are refused, so Bloch runs have none. The
GPU gathers the surface every sampled step with the other reads. A
perfectly conducting sphere backscatters as the Mie series says to 10⁻⁴,
and a dipole has the directivity, gain and realized gain it should.

## Accuracy

The tests compare against analytic answers:

- a plane wave across a periodic cell and through an open box at three
  angles reaches every probe within 1 % (3 % at oblique angles) of the
  source's pulse, and nothing stays in the grid once it has left;
- a lossy dielectric slab's standing and transmitted waves within 1.5 %
  at 60 cells per wavelength;
- a perfectly conducting sheet reflects everything, within 1 %;
- Lorentz and Drude slabs within 1.5 % of the analytic slab at 3, 5 and
  8 GHz, both polarizations;
- a perfectly conducting cylinder's field against the series within 0.7 %
  (H along it) and 2.6 % (E along it) at 30 cells per wavelength, where
  the staircase is 8 % and 14 % off;
- a lossy metal plate reflects as its surface impedance says, within
  1.5 %;
- a graded slab's fields alike within 0.5 % through the fixed and the
  general update;
- χ⁽²⁾ and χ⁽³⁾ slabs' harmonics within 1 % of the weak-field solution;
- ε_r switched from 1 to 4 under a pulse splits it as D and B continuity
  say, within 1 %;
- a conducting and a dielectric sphere scatter symmetrically about their
  planes of symmetry;
- a straight rectangular guide's ports reflect below 10⁻⁴ and transmit
  the grid's e^{−jβL} to 10⁻⁴; a square guide's degenerate pair splits a
  45° TEM pick evenly to 10⁻⁵; a filled stretch of guide conserves power
  to 2·10⁻⁴ and reflects within 3 % of the matched lines; a coaxial line
  carries its TEM mode unchanged to 10⁻⁵, staircased or conformal;
- the energy balance: a plane wave through an open box leaves a residual
  of 2·10⁻⁴ and scatters nothing, and past a conformal sphere 4·10⁻⁴; a lossy slab's reflected, transmitted
  and absorbed powers within 0.5 % of the analytic slab; a lossy metal
  plate absorbs what it does not reflect within 10⁻³; in a guide with a
  lossy stretch the balance closes to 10⁻³ and the absorbed power is
  what the S-parameters miss within 10⁻³;
- port signals carry a pulse through a straight guide with its peak.

## Mirror planes

With `symmetry: auto` (the default) the solver steps half the grid, or a
quarter or an eighth, where the model and a run's drives mirror through
the domain's middle ([design](../design/fdtd-3d-symmetry.md)):

1. The mesher meshes an axis whose faces are alike, whose materials
   mirror and which no element's or discrete port's path crosses with
   lines that mirror exactly about a line in the middle.
2. The solver checks the built grid against its image through that
   line: materials, conductors' walls, varying and lossy points, thin
   wires and elements, each element on the plane or with an image of
   its kind (resistors, inductors and capacitors of the same values,
   discrete ports of the same impedance). An axis that fails is noted:
   `no mirror plane at y = 10 mm: …`.
3. A run whose drives, discrete ports and sources, all lie on a plane
   has an even field there: it steps the half below it, a magnetic wall
   on the plane, and reads the other half as its image. It notes
   `excitation 'feed' stepped half the grid or less: it mirrors through
   x = 20 mm (magnetic wall)`.

4. Discrete ports that mirror each other through planes they lie off
   (two mirrored feeds, a 2 × 2 array), each run alone with the same
   signal, step together: the field splits into an even and an odd
   part through each such plane, each part steps the half (or less)
   with every port of the group driven by its share, and each port's
   run reads its sum of the parts. It notes `excitations 'left' and
   'right' stepped together as 2 mirror parts of a quarter of the grid
   each: they mirror through x = 20 mm, y = 20 mm`.

Results come back whole: S-parameters, port signals, probes, V/I,
monitors, far fields and energy balances read the image above the
plane, and the energy counts it. A run steps the whole grid when a
drive lies off the plane with no mirrored partner run, for
Bloch-periodic runs, ferrites, waveguide ports and plane waves, and on
[`fdtd_3d_gpu`](fdtd-3d-gpu.md) with nonlinear materials. Mirrored ports
run alone in models with nonlinear or time-varying materials, diodes or
circuits. The half run keeps the whole grid's memory, and a group of
parts one whole grid per part; on a GPU the parts fall back to runs
alone when they do not fit together.

A centered dipole steps a quarter of its grid, in 4.95 s against 10.0 s
on 32 threads and 1.68 s against 2.55 s on an RTX 3090 for a small box;
the results match the whole run's to rounding.

## Subgridding

A rectilinear mesh runs each line the model needs through the whole
domain, so a small model fills whole slabs of it with fine cells. With
`subgrid` `auto`, the default, the solver, and
[`fdtd_3d_gpu`](fdtd-3d-gpu.md#subgridding), steps the model in a fine
box inside a coarse grid instead ([design](../design/fdtd-3d-subgridding.md)),
where the box's points and the coarse grid's come to under 70 % of the
full mesh's; `on` does so wherever the model allows it:

1. The mesh is meshed as above. The box spans the conductors, the
   sheets, wires, elements and discrete ports, waveguide ports' regions,
   and the outputs' points and regions, widened by `subgrid_margin`
   cells of the background's size. Inside it the fine lines stay. It
   runs on to each waveguide port's face, the PML and all, and across a
   port without a region to that face's sides too; to an electric face
   it would come closer to than two of its cells, as a board on its
   ground does; and to an open face the model reaches, as a ground
   plane that runs out through the PML does. A box that would reach
   every face is refused (`not subgridded: the fine box would fill the
   domain`). Dielectrics may reach outside
   it. With local steps the box keeps at least `subgrid_ratio` + 3 of
   its cells past the model, and around a plane wave's or far field's
   box 4. A face whose padding is automatic is padded at least the
   larger of `subgrid_margin` and those cells, plus 2 · `subgrid_ratio`
   + 2 background cells, room for two coarse cells and one more; padding
   set by hand stays as set, and where it leaves no room the run notes
   `not subgridded: …`.
2. The coarse grid groups the box's lines, up to `subgrid_ratio` fine
   cells per coarse cell and no larger than the background's cell, so
   each coarse line inside the box is a fine line too; outside it, it
   meshes anew, grading up from the box's coarse cells, near the model
   as fine as the densest dielectric asks. It holds the background, the
   dielectrics, the PML and the domain's faces; the conductors, sheets
   and wires are left out of it.
3. Fine E on the box's surface is interpolated from the coarse E there;
   a coarse E of the surface takes its update from the coarse H outside
   and the fine H inside, the transpose of the interpolation, with the
   fine edges' masses lumped onto it. Each edge of the surface takes the
   ε and σ of the material at it, on either grid. The two grids keep one
   energy (lose it, where the surface cuts a lossy material) and step at
   the fine grid's time step, which the coupling keeps stable. A
   surface that would cut a conductor's wall, a thin wire or a
   dispersive or varying material is refused.
4. Where the box reaches a face, its surface ends there: the face's
   wall or PML is the fine box's own, its PML cells the coarse grid's,
   as the coarse grid keeps the box's first cell there. Where the box's
   sides cross a PML, each edge of the surface stretches the
   differences along the PML's axis as the CPML does, with its own ψ
   at its place on its grid. Local time steps do not take such a
   surface yet: a box that reaches a face steps both grids at its time
   step, with the note `no local time steps: the fine box reaches the
   domain's faces`.

The run notes `subgridded: a fine box of … points in a coarse grid of
…`, or why it was not (`not subgridded: the model with its margin
reaches the domain's faces along x`, or `… would save too little
against the full mesh's …`: then it runs on the full mesh).
A plane wave's total-field box and a far field's box (with no region of
its own) lie inside the fine box, two cells and one cell inside its
faces, as they lie inside a domain's open faces, so the coarse grid
carries only the scattered field out to the PML; with either, the box
spans the dielectrics too, so that the background surrounds the model.
A plane wave's signal is its value where it reaches the domain's
nearest corner, as without subgridding, so a far field's phase does not
move with the box.
Energy balances, monitors of the whole domain, periodic faces, a
waveguide port on a magnetic face and a conducting or varying
background leave the model on the full mesh (`not subgridded:
subgridding does not take … yet`): the coarse grid does not carry them
yet. A microstrip with an open stub in open space, ported on its x
faces over 40 × 20 mm, gives the full mesh's S-parameters within 0.001
on the fine box and coarse grid, on an electric floor and on a ground
sheet that runs out through the side faces' PML; the GPU gives the
CPU's within 10⁻⁶. Draw a
port's region generously: one that cuts the line's field reflects on
any mesh, and more or less as a box's sides pass near its walls (a
region 8 mm either side of a strip 1 mm up and 6 mm high reflected
0.08 at 2 GHz on the full mesh and 0.02 subgridded; 20 mm either side
and 20 mm high, 0.003 on both).
The mesh answer gives the fine box's mesh with the coarse grid around it
([Mesh](#mesh)).

Inside the fine box, a compact conductor, resistive sheet or thin wire,
no larger than 4 of the box's cells across, whose mesh would be finer
there than the box's cell over `subgrid_ratio` (a small sphere's
curvature, a narrow gap) goes to a box of its own: a finer grid that
holds only geometry, coupled to the fine box as the fine box is to the
coarse grid. Its lines then no longer run through the fine box. Boxes
reach `subgrid_margin` cells past their features and merge where they
come close; a box that would hold a port's, element's or source's end
or an output's point, or cuts another conductor, leaves its features
on the fine box, and so does one that cannot be coupled (the run notes
it, `left on its parent grid: …`). A box finds boxes of its own the
same way, up to three levels deep. With `subgrid_steps` `shared` every
grid steps at the finest one's time step; with `local` each box takes
as many steps per its parent's step as its own limit asks. The run
notes `boxed: 2 boxes in 2 levels of … points in a grid of …, up to 2,
then 3 steps per parent step`, or `no boxes: …` and the reason when the
grid cannot be built with boxes (it then runs on the fully fine mesh). Boxes step on
the CPU only for now: `fdtd_3d_gpu` keeps the fully fine mesh. With
boxes, mirror planes are off.

On the slow point of the RFID tag's study (442 k points, about 40 000
steps, 32 threads):

| | Points | Time | Lowest \|S₁₁\| | Largest change of S₁₁, 840–940 MHz |
|---|---|---|---|---|
| full mesh | 442 k | 71 s | 806 MHz | |
| ratio 2 | 54 k + 196 k | 52 s | 806 MHz | 0.004 |
| ratio 3 | 54 k + 133 k | 44 s | 804 MHz | 0.008 |
| ratio 4 | 54 k + 115 k | 41 s | 804 MHz | 0.010 |
| ratio 4, margin 2 | | 43 s | 806 MHz | 0.001 |
| ratio 5 | | 40 s | 804 MHz | 0.008 |

(The first rows ran with a margin of 1; the spectra are 2 MHz apart.)
The fast point runs in 26 s instead of 43 s. The coarse grid's time
goes mostly to its PML, which is most of its points.

## Speed

A dielectric sphere in an open box (60 mm, up to 10 GHz), 2 ns, on 32
threads of a Ryzen 9 7950X3D against an RTX 3090
([`fdtd_3d_gpu`](fdtd-3d-gpu.md)) (`cargo test --release -p
odezva-solvers-3d speed -- --ignored --nocapture`; `CELLS`, `DURATION`
and `THREADS` change the cells per wavelength, the time and the
threads):

| Cells per wavelength | Points | Steps | `fdtd_3d` | single | `fdtd_3d_gpu` |
|---|---|---|---|---|---|
| 20 | 0.53 M | 1477 | 3.0 s | 2.2 s | 1.9 s |
| 30 | | 2242 | 11.5 s | 8.0 s | 2.5 s |
| 40 | 2.5 M | 2953 | 33.4 s | 20.6 s | 3.6 s |

The update steps each row along x in loops of their own, the CPML's ψ
added only where the row has any, and each z plane's components in turn,
so that what they read stays in cache; the threads take stretches of
planes. On one thread it steps a point's six components in some 15 ns;
from about 8 cores on, large grids are bound by the memory's bandwidth
instead. Meshing and averaging the materials take 0.2 s of the 40-cell
run.

With `precision` set to `single` the fields and the CPML's ψ are kept
and stepped in single precision, the update's coefficients rounded to
it, as on the GPU; everything else (walls, ports, corrections, the
recording) reads and writes single points in double precision, and
spectra and energies are summed in it. It halves the fields' memory and
on large grids nearly halves the update's time. Its results agree with
double precision's to some 10⁻⁵ of their largest values (the test's
plane waves across every kind of boundary, a lossy sphere and a
conductor: within 2·10⁻⁵), as the GPU's do.
