# The 3D FDTD

Status: proposed on 2026-12-17, designed and started autonomously at the
user's request; to review. All five phases are built: phase 3 with
waveguide ports, S-parameters, port signals and the energy balance
([ports](fdtd-3d-ports.md), [solver](../solvers/fdtd-3d.md)), phase 4
with elements, discrete ports and sources on paths of edges, phase 5
with Bloch-periodic cells; see [phase 1 as built](#phase-1-as-built)
for where it differs from what follows, and [on a GPU](#on-a-gpu) for
`fdtd_3d_gpu`.

`fdtd_3d` solves Maxwell's equations by FDTD on a graded rectilinear Yee
grid in x, y and z, for [3D projects](project-3d.md). It follows the
[2D FDTD](fdtd-2d.md) wherever 3D does not ask for something else, and
it is written for a GPU from the start
([acceleration](acceleration.md), [2D on a GPU](fdtd-2d-gpu.md)), since
3D is where runs take minutes to hours.

## Grid and mesher

`rectilinear_3d` meshes each axis apart, as three 1D meshes whose planes
cross, with the 2D mesher's rules per axis: lines at every object's
bounding coordinates (box faces, sphere and cylinder extremes, extrusion
ends and profile vertices), uniform cells per interval from the shortest
wavelength over `cells_per_wavelength`, `max_grading` between
neighbors, and `min_cell_size`. The settings are the 2D mesher's.

## Fields and memory

- The six components are flat `f64` arrays, indexed
  `i = p + sx · (q + sy · r)` over x, y and z with one ghost layer per
  axis, as 2D does for two axes. Loops run over index ranges with no
  dispatch per point.
- **Coefficients are tables.** Each component's update takes a and b from
  a table of distinct pairs, indexed per point by a `u16` or `u32`: the
  2D GPU solver measured 13 % less time for it, and in 3D it saves a
  quarter of the memory: 6 fields, 6 indices against 6 fields and 12
  coefficients. The CPU solver steps the same tables, so both read one
  layout.
- **CPML** keeps ψ only inside the PML layers, as slabs per face, not
  over the whole grid: a 100³ grid with 12 cells of PML on each face
  would hold 12 ψ arrays of 10⁶ points otherwise.
- A run of 200³ points needs about 6 · 8 · 8 · 10⁶ = 384 MB of fields
  in f64; the GPU solver halves it in f32.

## Materials on the grid

As in 2D: each component averages ε (and μ) over its dual cell with
`subpixel` samples per axis, arithmetic along the interface and harmonic
across it, cut to a diagonal tensor. In 3D a dual cell has `subpixel³`
samples, so where the 2D solver samples 64 points per component, 3D
takes 512 at the default 8: it samples only the cells that two
materials share, found from each object's bounds, and every other cell
takes its one material. PEC is staircased in phase 1: a tangential E
inside a perfect conductor is held at 0.

## Updates and time step

- Fixed-coefficient updates for constant, non-dispersive components,
  the 1D general update for the others as lists stepped after them
  (phase 2), as in 2D.
- Δt ≤ 1 / (c √(1/Δx² + 1/Δy² + 1/Δz²)) on the smallest cells, refined
  as in 2D, at 0.95 of it.
- **Threads**: the update splits the grid into slabs of z planes stepped
  on the solver's thread pool.

## Boundaries

Open faces take a CPML as in 2D, 12 cells by default, with the same
stretch κ up to 15 (see
[Quirks and pitfalls](pitfalls.md#growing-fields-between-metal-walls));
electric and magnetic faces hold the tangential E or H at 0; periodic
faces wrap, with Bloch phases across them
([phase 5](#phase-5-bloch-periodic-cells)). Edges and corners where PML
slabs meet stretch along each of their axes, as CPML does by
construction.

## Sources

- **Plane waves** enter through a TF/SF box a few cells inside the open
  faces. Its six faces take the incident field from a 1D auxiliary grid
  along the direction of travel, matched to the main grid's dispersion
  at the angle, as in 2D; a wave along an axis is the special case.
- **Waveguide ports** (phase 3) need modes over a 2D cross-section: a
  2D finite-difference eigenproblem on the port face's own Yee mesh, for
  the transverse E and H of each mode at the center frequency. Modes go
  in by a TF/SF face and come out by overlap integrals, as in 2D.
- **Elements, discrete ports and sources** (phase 4) span paths of the
  grid's edges, their device on the middle one
  ([as built](#phase-4-elements-discrete-ports-and-sources)).

## Outputs

Probes interpolate at their point; monitors record the grid's points in
their region, a plane or a volume, in time or by running DFTs at their
frequencies. The recording is the shared one (`odezva-solver`'s
`recording`), with views over a 3D grid; it already says ahead which
steps read which taps, which the GPU solver gathers by.

## Code

- A crate `odezva-solvers-3d` with the program `odezva-fdtd-3d`,
  beside the 1D and 2D crates.
- What 2D and 3D share moves to shared code as 3D needs it, as 2D did with
  1D: the material sampling, the CPML coefficients, the 1D auxiliary grid
  of plane waves, the extrapolation and the stop. Tests of 2D stay as they
  are, as the check that a move changed nothing.

## Phases

1. **Basics**: the 3D project model (shapes, transforms, faces), the
   mesher, constant materials averaged over each cell, PEC staircased,
   every boundary with CPML, plane waves at any angle, probes and plane and
   volume monitors, the energy-decay and duration stops with
   extrapolation. Tests: a plane wave in an empty box (the TF/SF box
   leaks below −50 dB), a PEC cavity's resonances against the analytic
   ones, a dielectric sphere's scattering symmetric under the sphere's
   symmetries.
2. **Materials** as 2D takes them (dispersion, loss tangents, variation
   in space and time, nonlinearity, anisotropy) and conformal PEC
   (Dey–Mittra) with lossy metal.
3. **Waveguide ports** with the 2D mode solver, S-parameters, port
   signals and the energy balance.
4. **Elements** on paths of edges: lumped elements, diodes, Touchstone
   blocks, circuits, discrete ports and sources.
5. **Bloch-periodic cells** for oblique plane waves across periodic
   faces.

Then `fdtd_3d_gpu`, built as `fdtd_2d_gpu` was: the same code with the
field step on the GPU, temporal blocking worth trying first in 3D.

## Decisions

Proposed on 2026-12-17, to review:

- The phases above, in that order; phase 1 first, ports before elements,
  as for 2D.
- Coefficients as tables of distinct pairs indexed per point, in the CPU
  solver too.
- ψ only in the PML slabs.

## Phase 1 as built

Built on 2026-12-17, to review. It differs from the plan above in these:

- **No extrapolation** at first; it came on 2026-12-18, as in 2D
  ([solver](../solvers/fdtd-3d.md#stopping)).
- **Tests** replace the PEC cavity, which plane waves alone cannot
  excite, with a perfectly conducting sheet and a lossy slab across a
  periodic cell against their analytic fields. The TF/SF box is checked
  by every probe reading nothing (below 10⁻⁴ of the pulse) once the pulse
  has left an open box, at three oblique angles.
- **Subpixel** sampling defaults to 4 per axis (64 samples a dual cell),
  not 8: a cell is first checked at its 27 corners, edge middles and
  middle, and only cells two materials share are sampled finely.
- **Breakpoints** are objects' bounding boxes and, for an untapered
  extrusion of a polygon (a sheet's too), its straight sides that run
  along an axis: past its bounds only they keep a strip's width or a
  notch's depth. Slanted sides, arcs and other vertices add none, so a
  polygon with many corners does not crowd the grid.
- **Coefficient indices** are `u32`; the table also holds each entry's ε
  (or μ) and σ for the recording and the energy.
- **A tangential E is held** where its own point lies in or on a
  conductor: the middle of its dual cell is not the point on a graded
  axis, and a face node would otherwise escape.
- **Corrections before copies.** The TF/SF corrections are added before
  periodic axes copy the first node to the last and fill H's ghosts;
  copied first, the copies miss the incident field and the cell stops
  being uniform near the box's faces.
- **Shared code**: the mesh lines (`odezva_fdtd::grid`) and the plane
  waves' 1D grid with its matched spacing, now along any of three axes
  (`odezva_fdtd::plane`), moved out of the 2D solver; 2D uses them
  unchanged.

## Phase 2: general materials

Built on 2026-12-17, to review: materials that vary in space or time,
dispersive (Debye, Lorentz, Drude, loss tangents, tables) and nonlinear
ones, on the CPU. Conformal PEC with lossy metal is still to come.

- **Three kinds of point.** Each point's dual cell is classified once:
  constant materials take an entry of the table as before; a material
  that varies in space only is read at the point by a runtime per axis
  and averaged as a constant one, so its point stays in the fixed update
  (and on the GPU); a material that varies in time, is dispersive or is
  nonlinear makes the point a *site* of the general update. Sites whose
  place the walls hold at 0 are dropped.
- **The shared point.** Sites become `odezva_fdtd::point::Point`s, the
  same D/B update with poles, conductivity and χ⁽²⁾/χ⁽³⁾ the 1D and 2D
  solvers step; a runtime per axis evaluates their materials at
  t + Δt/2 (μ_r, σ) and t + Δt (ε_r, σ_m).
- **The drive taken back.** The fixed loop steps every point, a site with
  coefficients at the lowest value its materials take; the general step
  recovers its drive from that, `s = (x⁺ − a·x) / b`, with x kept before
  the loop. The drive then holds the curl, the PML's ψ and the plane
  waves' corrections, which are all added as `b ·` something, so no
  general code knows of PMLs or TF/SF boxes. 2D instead lists each site's
  curl terms; 3D would need six per point.
- **Nonlinear E** reads the other two E components' squares, each
  averaged over its four neighbors, for the field's magnitude.
- **The background** must stay plain (constant, linear, isotropic) for
  plane waves, which its 1D grid carries.
- **Not on the GPU** yet: `fdtd_3d_gpu` refuses general points, and its
  capabilities leave them out; space-varying materials step there.

## Phase 2: conformal walls and lossy metal

Built on 2026-12-17, to review, as the [2D conductors](fdtd-2d-conductors.md)
but simpler: every H component lies at the middle of a cell face whose
contour is four E edges, so one update covers all three.

- **The face update** (Dey–Mittra): a face that a conductor cuts takes
  μ A ∂H/∂t = −Σ ±ℓ E over its open area A and its edges' open lengths ℓ,
  from 32 samples along each edge and 32² over the face. Faces in the
  PML take the walls' media instead (below).
- **E in a conductor** whose edge is partly outside it is stepped, its
  value standing for the open part, as in 2D; one wholly inside is held
  at 0.
- **One share per edge.** Every edge takes the same open share in each
  face it bounds, so in e = (ℓ/Δ) E the update is Yee's with ε Δ/ℓ on
  each edge and μ A/(ΔΔ) on each face: it keeps its energy, and a port's
  mode solver takes these media and is exact on the walls.
- **Small faces borrow area.** Gershgorin's bound is looser in 3D than
  in 2D (an uncut cube's row at the Courant limit is 16/3, not 4), so a
  cut face's row is held instead to its uncut row times 0.95 / Courant²,
  the share of the step the run leaves, which is 2D's margin. A face too
  small for its edges is first asked whether it is a strip: two opposite
  edges' shares equal to its area, as where a conductor runs along it
  unchanged. Then the other two edges, which run along the conductor,
  take less, down to what the row allows, in all their faces, and the
  face keeps its area; their E carries none of a guide's TEM or TE mode,
  which so keeps its speed exactly. Faces within one and a half cells of
  a conductor's bounds are sampled, so every face of a capped edge is
  known; the faces are planned again with the caps. Any other face
  borrows area from its neighbors in the same plane (the enlarged-cell
  technique), across its most open edges first: a share β of a
  neighbor's area joins the face's, and its H stands for the circulation
  around both, the neighbor's edges weighted by β. A neighbor lends at
  most half its area, and only one that needs none itself and whose E
  all take the main update (not a dispersive or varying medium's). To keep the
  update's energy, the lender's E edges see β of the borrower's H in
  place of as much of the lender's, the transpose of the borrower's row,
  so the lender's mass is its area less what it lent; charge stays
  conserved too, as the update is still a curl and its transpose. These
  terms are a list stepped after E, as the walls are after H, each with
  its E's medium as the run has it (an E that some later stage holds at
  0 takes none). A face on the domain's face neither borrows nor lends,
  as faces in the PML do not: its edges step in the PML, which the
  borrowed terms do not follow, and a coax into the PML grew. What no
  neighbor can lend, the face still counts as larger, its open edges'
  weighted share over the factor. Before, every small face counted as
  larger, which made the walls first order: a circular guide's TE11 was
  off by −0.87, −0.37, −0.25 % at 15, 30, 60 cells per wavelength; now
  −0.25, −0.069, −0.017 %. The port's mode solver takes the borrowing in
  its plane: the lender's H as the E see it is (1 − B) H_n + Σ β H_s.
  An edge with a face in the PML is capped too: the PML continues the
  face's walls.
- **Walls into the PML.** The PML steps Yee's update, with its stretch,
  on every face, so it continues the walls as the media they are there:
  an E on an open face, or in the PML beyond it, takes its counterpart's
  ε on the face over the counterpart's open share, and is held at 0
  where the walls close that whole; an H beyond the face, across it,
  takes its counterpart's μ times its open area. An edge on the face
  bounds faces on both sides, so the walls step it whole too, its share
  in its medium: each edge keeps one length in all its faces, the update
  its energy, and a line its impedance into the PML
  ([pitfall](pitfalls.md#conformal-walls-that-grew-in-the-pml)). An H
  along the PML's axis keeps its own μ: the small μ a cut face gives it
  made the PML too anisotropic, and it grew late. Without the held edges
  a guide drawn as metal with a vacuum box inside widened by up to a
  cell where it entered the PML and reflected
  ([pitfall](pitfalls.md#a-guide-widened-in-the-pml)).
- **Lossy metal** puts its surface impedance on the cut H as in 2D, the
  wall's length over the face's open area as its weight. On the
  staircase a lossy metal's faces still carry it, at the whole face.
- **Not on the GPU**: lossy metal; `fdtd_3d_gpu` steps the perfect
  conductors' walls with a kernel of its own after the H update.
- **Energy balance** (phase 3): the metal's walls absorb their surface
  field against the H beside them, over each wall's area; the plate's
  test checks that against what it does not reflect. The flux surfaces
  take a cut edge's E by its share.
- **Plane waves and port launches** that cross a wall correct its H by
  the wall's own terms.

Tests: a perfectly conducting cylinder across a cell periodic along y,
against the series: with H along the axis 2 % and 0.7 % at 15 and 30
cells per wavelength (the staircase 8 %); with E along it 4.9 % and 2.6 %
(14 %), first order as in 2D. A lossy plate (σ = 100 S/m) reflects as
its surface impedance says, within 1.5 %, and a perfectly conducting and
a lossy sphere stay stable over 3·10⁴ steps.

## Phase 4: elements, discrete ports and sources

Built on 2026-12-17, to review:

- **Paths of edges**, as CST's discrete edge ports: both ends snap to
  mesh lines, which the mesher puts through them, and the path runs
  along x, then y, then z. One axis order keeps a path predictable from
  its two points; a path along the shortest diagonal of the grid would
  turn at each cell.
- **The device on the middle edge**, the rest a perfect wire held at 0
  through the coefficient table's entry 0. A device per edge instead
  would split one resistor into a series of them whose values depend on
  the mesh.
- **The 2D engine as it is.** A device's E and J are V/s and I/s, s its
  pitch for diodes, sources and circuits and 1 m for the rest, so the
  shared engine needs no 3D change: the edge's weight g = ±Δ/s gives the
  sheet's E, its coupling h = ±s/A turns the sheet's current into the
  current density the edge's update takes. Energies and powers are the
  engine's times s².
- **Refused, not repaired**: a device on an edge held at 0 (in a
  conductor, on an electric or open face, on a periodic axis' far face),
  on a conductor's cut wall or on a general material's edge, and paths
  sharing an edge.
- **Not yet**: elements on the GPU, current densities and field
  sources.

## Phase 5: Bloch-periodic cells

Built on 2026-12-17, to review: 2D's Bloch runs
([design](fdtd-2d-bloch.md)) on the 3D grid.

- **The feed is shared.** 2D's 1D grid along the normal, with the
  transverse wavenumber as a coupling term, moved to `odezva-fdtd`'s
  `bloch`. In 3D the wavenumber along the faces may cross both periodic
  axes; in axes (u, v, n), u along the grid's own transverse wavenumber
  k̃ = (k̃ₓ, k̃ᵧ) and v = n × u, nothing varies along v, so the wave is
  2D's TE (E along v) plus TM (E along u), each 3D component its share of
  u, v or n. The 3D grid's curls on e^{−jk·t} give k̃ × exactly, so the
  split holds on the grid, not only in the limit.
- **One open axis.** The wave enters through one pair of open faces, the
  others periodic or walls: a second open axis would need a box with
  faces the 1D grid along the normal cannot feed.
- **Two real field sets** with their own general points and walls; H's
  ghosts and E's last nodes on periodic axes take the far side turned by
  the period's phase after each update, over the plain copies.
- **The PML's matched loss** of 2 % of σ, as in 2D. A 3D cell with a slab
  guiding below its cutoff did not grow without it over 2·10⁵ steps; the
  loss stays for the cases 2D met, and no test guards it in 3D.
- **Refused**: waveguide ports, elements, discrete ports and sources,
  nonlinear materials and the GPU.

## Straight thin wires

Built on 2026-12-23 on the CPU (issue 13 of the
[validation](validation.md)): a wire with `straight` runs straight from
each point to the next, at any angle and off the mesh lines, where a
wire along the axes is a staircase on them (`fdtd_3d/oblique.rs`).

- **A line beside the grid** (Holland and Simpson; at any angle
  Guiffaut, Reineix and Pecqueux, 2012): currents on segments about a
  cell long along the true path, charges at the nodes between them, the
  telegrapher's equations L' ∂I/∂t = ⟨E·t⟩ − ∂(q/C')/∂s, ∂q/∂t = −∂I/∂s.
  I steps half a step after E, from E and the charges, and enters E's
  update as a current density; the charges step with E.
- **Charge-conserving deposition** (Esirkepov, 2001). The grid holds the
  wire's charge spread over its nodes by quadratic B-splines; a segment's
  current goes on the E edges so that each node's charge changes by what
  its edges carry, moving a unit charge along the path in steps of at
  most half a cell. The segment sees the voltage along the same edges,
  the transpose, so the update keeps its energy. A first version spread
  the current with the same splines but did not conserve charge: a
  slanted wire rang 0.9 % high at 30° and 1.2 % low at 45°, with a
  spurious mode at 6 GHz ([pitfalls](pitfalls.md)).
- **The in-cell part**: the grid carries the wire as one of radius R0,
  what its splines spread it over, and L' = μ ln(R0/a)/2π, C' =
  2π ε/ln(R0/a) hold the field between R0 and the radius a. R0 comes
  from the square lattice's Green function over the splines across each
  component's axis at the segment's middle, weighted by the tangent's
  share along it: 0.61 to 0.72 of a cell, by where the wire lies in it.
  ln(R0/a) below 0.5 is refused.
- **Ends and joins**: wires that share an end point join there, at one
  node; a free end's node has half a segment's length; one in a
  conductor or on an electric face is grounded, at no potential. Splines
  that reach past an electric face land on their images inside it (a
  charge and a current along the face change sign, a current across it
  keeps it): dropped, a monopole on the face rang 4.6 % high.
- **Checked** against a moment method: a free 150 mm wire of radius
  0.5 mm backscatters most at 0.930 GHz; along z 0.9356, half a cell off
  the lines 0.9368, at 30° 0.9347, at 45° 0.9338 GHz, at 40 cells per
  wavelength. Its time step is the grid's.
- **Devices** (step 3): a port's or element's end on a straight wire
  joins it at the end's grid node, where the wire's node holds no charge
  of its own: its segments carry their charge from the splines to that
  node alone (Esirkepov's decomposition holds for any shapes that are
  products per axis), and the device's path takes it on, as on a wire
  along the axes. A stretch between both ends of one device is left to
  it. A 150 mm dipole fed by a 2 mm port resonates at 0.9751, 0.9549,
  0.9490, 0.9465 of c/2L at 20, 40, 60, 80 cells per wavelength, toward
  the moment method's 0.9448, about at second order; drawn as arms, as
  one wire, or with its arms at 30°, within 0.06 % at 40.
- **On the GPU** (step 4): the same update in two kernels around E's,
  one thread per segment for the currents, then one per E edge the wires
  give to, gathering its segments (no float adds at once on a GPU), and
  one per node for the charges; the wires' words and state lie in the
  elements' buffer, so no binding is added. A 30° dipole with its port
  beside a loaded wire agrees with the CPU within 5·10⁻⁷ in S11.
- **Lossy metal**: the surface impedance per length, Zs/2πa, fitted as
  the walls' is, a series of R jω/(jω + p) terms (exact for the
  admittance's branches, since Zs = (jωμ/σ) Ys), stepped with the
  current, implicit in the new one, by the trapezoidal rule; the balance
  takes each segment's current against the impedance's voltage. It holds
  where the skin depth is well under the radius. On a line of a wire of
  radius 0.1 mm, σ 5·10⁶ S/m, 4 mm over ground, 200 mm, ended in its
  60 acosh(h/a) = 263 Ω, the wire takes R' ℓ/Z of the power within
  2.1 % from 0.7 to 1.3 GHz (2.8–3.9 %), the balance closing within
  10⁻³; the GPU agrees within 3·10⁻⁷ in S11.
- **Joins with wires along the axes**: where one's end lies on the
  other (an end on a straight wire's path, or a straight wire's end on a
  run), the mesher puts a node, the wire along the axes takes its end
  as joined rather than free, and the straight wire joins the grid node
  as it does a device's end: its node there holds no charge, its
  segments carry theirs to the node, and the edges the wire along the
  axes holds take what reaches them. Joins within one model are neutral;
  across the two, the models' small difference per length makes a
  stepped line, so a dipole's arm half of each swings its resonance by
  ±2.2 % at 40 cells per wavelength, ±1.4 % at 80, by which half is
  nearer the feed, the two orders' mean where the arm's halves put it
  ([pitfall](pitfalls.md#a-wire-half-straight-half-along-the-axes-that-resonated-by-its-order)).
- **In a subgrid**: the fine box holds every wire and the coarse grid
  none, so on the GPU straight wires step in the fine box as in a grid
  of their own; a subgridded dipole of arms tilted by 30° agrees with
  the CPU within 2·10⁻⁷ in S11.

## On a GPU

Built on 2026-12-17, to review: `fdtd_3d_gpu`, phase 1 stepped on the
GPU ([solver](../solvers/fdtd-3d-gpu.md)), as `fdtd_2d_gpu` was but for:

- **The 1D grids on the GPU.** The plane waves' 1D grids step on the
  GPU beside the fields, each correction interpolating them where its
  term lies; the CPU sends only each wave's source per step. 2D's
  corrections, computed on the CPU and sent per step, would cost some
  10⁵ values a step in 3D.
- **Corrections per target**: the terms that add to one value are summed
  by one thread, so that waves, edges and corners never race.
- **Copies in axis order**: H's ghosts and E's periodic copies run one
  axis after another, as on the CPU, where an edge's copy reads another
  axis' copy.
- **Generated updates**: each component's update is written out for its
  axes when the run starts, with ψ only where its axes have PML.
- **Energy** sums ε E² and μ H² times each point's volume, from the axes'
  lengths, instead of a weight per point.
- **Not tried yet**: temporal blocking and 16-bit coefficient indices,
  for the memory traffic that bounds the update.
- **Conductors' walls** (phase 2): a kernel after the H update adds each
  cut face's terms, one thread a face, from a buffer of headers and
  terms as 2D's. A lossy metal's face adds its currents' memory there,
  and a kernel after H's corrections steps the currents and keeps the
  middle H and the wall's E for the energy balance (2026-12-20).
- **Elements, discrete ports and sources** (2026-12-20): the shared
  elements' engine gives each linear sheet's step as an affine map,
  `Run::affine`, held to `Run::step` by a test. A second run of the
  engine plans a batch's maps on the CPU; the GPU steps each sheet after
  E's update from its map, a state of up to 32 values; and the CPU
  replays the engine from the E the GPU gathers, so its books stay the
  only ones. Maps of sheets whose values do not vary are sent once, the
  others' per step with the drives. Diodes and circuits, whose steps are
  Newton solves, stay on the CPU: the GPU then takes one step a batch,
  and the next batch first puts their E as the replay solved it back
  (`solved_e`). Porting the diode's model to f32 shaders would have
  doubled the engine and its convergence; the round trip costs some
  0.5 ms a step instead. Since the same day the next step is encoded
  while the GPU takes this one, its drives written only once the CPU
  has solved (`prepare`, then `send`): 5–7% faster, the rest being the
  submission's and the read-back's own latency, which only solving the
  diodes on the GPU would remove. Against the CPU, a strip line with a
  discrete port, a parallel RLC and a time-varying series one agrees to
  10⁻⁶ in S₁₁ and the balance, sources and a lossy plate and sphere to
  10⁻⁶ of the peak, and a diode and a resistor–diode circuit driven into
  conduction to 4·10⁻⁷.
- **Bloch-periodic cells** (2026-12-20): both field sets in one buffer
  each, every set's range bound in a bind group of its own (offsets
  aligned as the GPU asks), so every kernel is the one-set kernel. A
  step runs H's kernels per set, then a wrap kernel per periodic axis,
  bound as the real set with the imaginary one as `other`, then E's per
  set and its wraps. The wraps are the CPU's `Bloch` copies in the same
  order, after the plain copies. The feed's values do not go to the GPU:
  every correction reads the feed at one place along the normal, so the
  places are few, and the CPU steps a copy of the feed a batch ahead and
  sends their values with each step's drives; each correction's terms
  carry its phase per set. An oblique wave onto a slab and a lossy
  sphere agrees with the CPU to 4·10⁻⁷ of the peak and 2·10⁻⁷ in the
  balance.
- **General points** (phase 2): a kernel before each update keeps the
  points' fields (and E⊥² for nonlinear ones), and one after the
  corrections steps them as the shared point does, from the drive the
  fixed update took, with their fluxes and polarizations in a state
  buffer. Values that change in time are evaluated on the CPU per batch,
  replaying the CPU's order (μ_r and σ half a step before ε_r and σ_m),
  and sent after the waves' drives, a slot per point. A nonlinear point's
  Newton solve does not check its incremental permittivity on the GPU.
  Against the CPU, a graded and time-varying Lorentz slab, a switching
  Drude sphere with magnetic Debye terms and a χ⁽²⁾/χ⁽³⁾ block agree to
  3·10⁻⁵ of the peak.
