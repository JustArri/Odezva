# Quirks and pitfalls

Problems met while building Odezva that were not obvious from the code,
how they showed, and how they were solved. Each entry names the test
that guards it, where there is one.

## Solvers

### Growing fields between metal walls

**Seen in** the 2D and 3D FDTD: a channel with electric walls along its
sides, open ends, a plane wave along it and any scatterer inside. Long
after the pulse had passed, the field grew exponentially: about 25× in
30 ns in 3D, and 7000× in 80 ns in 2D. The same project with open sides
decayed as it should, and so did the empty channel.

**Cause:** the CPML at the open ends. Between metal walls, waves just
above the channel's cutoff travel very slowly along it, so they stay in
the PML for a long time. CPML with only σ and the frequency shift α
(κ = 1) is known to be weakly unstable for such waves: the scatterer
keeps converting the pulse into them, and the PML fed them instead of
absorbing them. Neither a smaller time step nor single precision was the
cause; the CPU in f64 grew alike.

**What did not help enough:** a larger α (10× the shift slowed the
growth but did not stop it; 100× held it in 3D, but in 2D a larger α
broke the port and slab-guide reflection tests), and a thicker PML (24 cells stopped it in 3D but doubles the
PML's cost for every project).

**Fix:** the PML also stretches the grid. κ rises from 1 at the PML's
inner edge to 15 at its outer end, cubically like σ, and the derivatives
inside the PML are divided by it (the inverse cell lengths), with
b = exp(−(σ/κ + α) Δt/ε₀) and c = σ/(σ + κα) (b − 1) on the derivative
already divided by κ. This is the standard CFS-CPML; the solvers simply
had κ fixed at 1.

**Choosing κ:**

| κ_max | Lossless 2D case over 800 ns | 2D reflection tests |
|---|---|---|
| 1 (before) | grows without end: 2·10¹⁴ by 240 ns | pass |
| 15 | creeps 0.86 → 1.04 | pass |
| 20 | settles, 0.85 → 0.82 | one fails: TE \|S₁₁\| 1.0007·10⁻³ against 10⁻³ |
| 30 | settles, 0.86 → 0.84 | four fail, \|S₁₁\| up to 0.03 |

Of the values tried, κ = 15 is the largest the reflection tests accept.

**Known limit:** with no loss anywhere, a field near cutoff can still
creep up slowly, about 20 % over 800 ns (thousands of periods). Any loss
in the scatterer makes it decay to nothing. A run that long, lossless and
walled should be watched; a sturdier fix is to have ports, not open
faces, end a waveguide.

**Guarded by:** `metal_walls_with_a_scatterer_stay_stable` in both
`fdtd_2d` and `fdtd_3d`. Each fails without κ. The setups measured above
put E along the walls, which is now refused (next entry); the tests use
allowed ones.

### Plane waves along metal walls

A plane wave travelling along electric side walls had E tangential to
the walls where the total-field box meets them, which the walls force to
0. Only the total field then obeys the wall; the injected and the
scattered fields do not, and both are wrong. The project model now
refuses it (`boundary_mismatch` on the polarization): E must cross an
electric wall the wave travels beside, H a magnetic one
(`a_plane_wave_along_a_wall_must_meet_its_condition`).

That made the first regression tests for the growing fields above
invalid, since they used such a wave. Allowed setups still show the
growth without κ, but more weakly: in 3D, electric x faces and magnetic
y faces with E along x grow from 2·10⁻⁴ to 1.3·10⁻³ between 12 and 40 ns
with κ = 1, and keep decaying with κ = 15. In 2D no allowed plane wave
showed it, but a waveguide port's TE_y mode into the same channel did,
about threefold every 10 ns, so the 2D test drives a port.

### WGSL reserves `target`

A WGSL variable named `target` fails to compile: the word is reserved.
The 3D GPU shader calls it `place`.

### GPU and CPU agreement

The GPU solvers step in f32 and sum energies in f64. Against the CPU
solvers (f64), fields agree to between 10⁻⁷ and 1.2·10⁻⁵ of their peak,
so tests compare to 10⁻⁴ of the peak. Components that are 0 by symmetry
show f32 noise around 3·10⁻⁷ of the peak.

Corrections that write to one field value from several sources (plane
waves, PML edges and corners) race on a GPU. They are grouped per target
value (CSR: targets with their first term and count), so one thread adds
all of a value's terms.

### Diverged fields passed for decayed

A first build of the 3D conformal walls filled the fields with NaN in
the first steps. The energy-decay stop compares the energy with its
peak; NaN never raised the peak above 0, and a peak of 0 counts as
decayed, so the run stopped after some 500 steps and returned NaN
fields with no error, which a test's largest-error fold then skipped
(`f64::max` ignores NaN). The 3D run now fails when its energy is not
finite.

### Periodic copies are not stepped

The NaN came from cell faces on a periodic axis' last node. Its E are
copies of the first node's, so their coefficients are 0, as a held E's
are. The conformal floor weighted each edge by its E's coefficient; with
all four at 0 it became 0/0 and the face's open area 0. The floor now
uses the edges' shares alone, since their E all lie in the medium
outside the conductor.

### Monitors snap to grid lines

A field monitor along a line samples the grid line nearest it, not the
line itself. Comparing a cylinder's field on the line z = 50 mm with
the series there left a constant offset of k·Δz (4 % for 0.4 mm at
5 GHz) that looked like a solver error. Tests take the positions from
the snapshot's own grid.

### A rod in a periodic cell rings for long

A cylinder across a cell periodic along its axis is a 2D scatterer, whose
field decays as a power of time, not exponentially. Stopping on energy
decay at −50 dB took 60 s for a small cell, so the test stops after a
fixed 3 ns, when the 5 GHz response is complete.

### Sampling varying materials in 3D

Before a run, a material that varies is sampled over each region it
fills, and over the run's duration, for the range of values the time
step must allow. 2D takes 33 points per axis; 3D first took 33³, some
36 000 points per region and axis, which made a small test spend over a
minute before its first step. 3D takes 12 per axis (1 728 points).

### A staircased coax without its TEM mode

On the staircase (`subpixel` 1) a tangential E was held when its point
lay in a conductor. An edge whose middle is inside a curved conductor
but one end is not then joined a node outside it to the conductor: that
node's E along the guide stayed free, so it could hold no surface
charge, and a coaxial line had no TEM mode at all (the port's mode
solver found none). An E is now held only when its whole edge, ends
included, lies in conductors, as the conformal walls already took it;
the staircased coax then carries its TEM mode to 10⁻⁶.

### Conformal walls lost a little energy

A coaxial line with an inner conductor 2.4 cells in radius transmitted
0.75 % less power than it should, and slowed its TEM mode by 2 %. Two
causes, each found with the 3D energy balance:

- **The ports' staircased slabs.** An edge on the slab's last plane took
  its staircase length in the slab's faces and its conformal one in the
  next, so the update no longer conserved energy; the loss did not grow
  with the line's length. Giving it one length everywhere conserved the
  energy but reflected 20 %, as the two schemes carry a TEM field with
  different E near the conductor. Ports now solve their modes in the
  walls' media ([ports](fdtd-3d-ports.md)), with no slab.
- **The floor.** A strip along the conductor too small for its edges
  counted as larger, which made μ there larger than its edge's ε allows
  a TEM mode: the line ran slow, less so at a smaller step. Such strips
  now keep their areas, and the two edges along the conductor take less
  ([walls](fdtd-3d.md)).

The conformal coax now matches the staircase's 10⁻⁵, and its energy
closes to 10⁻⁶.

### A thin PML reflects guided modes

A waveguide mode is two plane waves meeting the guide's end at an angle
(up to 50° for TE10 near the top of its band). There 12 cells of PML,
2 mm each, reflected 1 %, which the port measured as |S11|; 24 cells, or
cells half as large, bring it below 10⁻⁴. The port tests take 24.

### A line that carries DC rings past the decay level

A parallel-plate line open at both ends carries a TEM mode down to DC.
With a lumped element or a discrete port across it, the 3D run's energy
fell to about −60 dB and then hardly decayed: what little the pulse puts
in near DC travels to the PML, whose shift α makes it a poor absorber
there, and comes back. The spectra in the band are barely affected (the
run says so), but an energy balance read before the tail is gone missed
0.5 % at a capacitor's resonance with the port.

**Fix:** none in the solver; a run that needs the last 10⁻³ stops lower
or later. `strip_run` in the 3D tests stops at −80 dB or 200 ns.

### A far field on a ground plane lost 6 % of its directivity

A monopole on an electric wall had directivity 2.87 where twice the
dipole's 1.52 was due. The pattern's power, integrated over the sphere by
the trapezoid rule in θ, counted the row at θ = 90° fully, but the field
ends there: below the wall it is 0. The row is the end of the
hemisphere's integral and weighs half.

**Fix:** directions along a wall's plane count half in the pattern's
power; the monopole now has 3.06.

### A guide widened in the PML

A horn's WR-90 feed, metal walls with a vacuum box inside, ended on the
port's open face. With the default subpixel the port refused it: "the
structure changes between the z_min face and the port's measuring
plane". Staircased instead, its incident power was 0.33 W of ½ W, its
balance missed 13 %, and |S11| was 0.11 near cutoff, falling with
frequency.

Two things met. The vacuum box claims the guide's inner surface (a box
holds its boundary, and the later object wins), so on the staircase the
E along that surface is free and the grid's guide is a node wider than
the region drawn on it; the port's mode, closed at the region's edges,
did not fit it. With conformal walls those edges are closed by the
strip cap, but the cap skipped an edge with a face in the PML, which
left a one-cell slot on the face plane; and in the PML, on the
staircase, the guide widened again. A guide 20 mm wide meeting one
21.6 mm wide reflects 0.107 at 8.5 GHz and 0.023 at 12 GHz, which the
runs showed.

**Fix:** the cap counts faces in the PML; every E on an open face or in
the PML whose counterpart on the face the walls close whole is held; a
port's region moves out to the grid's held line, up to three nodes.
`a_port_inside_a_metal_guide_launches_its_mode_whole` checks both
subpixel settings.

### Conformal walls that grew in the PML

A coaxial line whose conductors ran out through open faces, with ports
or a plain current source, decayed to about 10⁻⁴ of its peak and then
grew tenfold every 12 ns; the GPU run diverged at 82–100 ns. Staircased
walls, a square coax and a closed coax stayed stable, and a deeper PML
grew as well. c10 and c47 stopped at 10 ns to stay clear of it.

The conformal update keeps its energy only while each edge takes one
length in every face it bounds (see `walls.rs`). The walls stopped at the
PML, whose faces stayed on the staircase, so an E on the PML's face that
a conductor cut entered the conformal face outside at its open length
and the staircase face inside at its whole one: two faces weighing one
edge apart, the update was no longer symmetric, and its slow modes grew.

**Fix:** the PML continues the walls as their media, which in Yee's
update they are (ε Δ/ℓ on an edge, μ A/Δ² on a face). An edge on the
face is stepped whole, its share in its ε; every E beyond takes its
counterpart's ε over that share, and every H across the PML's axis its
counterpart's μ times its open area. Two tries on the way: stepping the
face's edges whole on the bare staircase was stable but changed the
line's cross-section at the face plane, and reflected 2.5–5 % on the
coax; giving every H in the PML its counterpart's area, the H along the
PML's axis too, was exact (|S11| 2·10⁻⁶) but grew again past 250 ns, as
a PML in too anisotropic a medium does. The H along the axis now keeps
its own μ. Beyond a tilted port, whose plane is sheared, an H's open
area is floored by its own edges' shares, as the walls' area floor does
inside, or the 30° coax diverged within a nanosecond; beyond a straight
port the floor stays off, as it would change the port plane's media by
10⁻⁴ and trip the port's structure check. A port compares the planes'
media rather than their cuts.
The open coax decays and stays near 10⁻⁷ of its peak over 400 ns on the
CPU and the GPU, and the coax tests' |S11| is 2·10⁻⁶.
`conformal_walls_into_the_pml_stay_stable` checks both (it grew 2·10⁴
times over its second half before).

### Surface current low on a thin wire

**Seen in** the 3D FDTD's surface current monitor: on a coaxial line at
40 cells per wavelength, the inner conductor (3 mm, 2.4 cells in radius)
carried 30–40 % less current than the outer one, yet I = c Q′ held on
each within 0.04 %.

**Cause:** the samples are taken half a cell out, where Yee puts H, and
around a wire H falls as 1/r: a / (a + d) is 0.83 there. The charge,
from D_r, falls alike, which is why the two agreed.

**Fix:** each facet carries its shape operator S from the geometry, and
the sample is carried back to the surface by (I + d S) for H and
(1 + d tr S) for the normal D, exact for a wire or a bore and still
linear. The two conductors then agree within 3 %, 1.5 % at twice the
resolution. Guarded by
`a_coaxial_lines_surface_current_and_charge_agree_and_balance`.

### Surface current beside a 2D conformal wall

**Seen in** the 2D FDTD's surface current monitor: on a conducting rod
with E along it, J_s scattered 8 % about the series from piece to piece,
as much at 120 cells per wavelength as at 30 (the mesher refined the
rod alike at both). With H along the rod it was within 0.4 %.

**Cause:** in TE_y a cut H edge's distance to the wall is floored so its
E_y node's row stays within the time step's bound. At the Courant step
of 0.95 the floor was about 0.4 of the edge, and on the rod 64 of 80 cut
edges were floored, by 0.28 of an edge on average: the wall sat up to
0.4 cell from where it is. An H monitor showed it too, 13 % of the peak
in the first cell off the wall.

**Fix:** where the floor would bind and the wall is under half an edge
from the node, the node is held at 0 and the edges into it from outside
reach to the true wall beyond it, needing no floor
([how](fdtd-2d-conductors.md#stability-at-the-same-time-step)). The
rod's J_s is within 2.4 % read half a cell out, its near field within
5.1 %, and E-along scattering widths 2.6 % and 0.67 % at 15 and 30
cells per wavelength. A first workaround read the in-plane H two cells
out; it cost a flat sheet 0.5 % and is gone. Guarded by
`the_field_beside_a_conformal_wall_is_the_series_field` and
`a_conducting_rod_carries_the_current_and_charge_the_series_says`.

### A loop's current that is not the wire's

**Seen in** the 2D current monitor's tests: a loop 2 mm around a
conducting rod read the series' rod current within 1 % at 2.4 GHz but
40 % below it at 10 GHz, and a coaxial line's V / I carried a phase that
grew with frequency.

**Cause:** neither was a bug. A current monitor gives the total current,
∮H·dl, so it adds the displacement current jωε ∫E dA through the vacuum
inside the loop, which grows as ω² near a wire and opposes its current.
And the loop lies on cell centers, half a cell along the line from the
voltage path's nodes, so the current lags the voltage by the time the
wave takes over that half cell, 1.9 ps in the coax.

**Fix:** the tests compare with the series' ∮H·dl along the same
rectangle, and check |V / I| and a delay constant over frequency. The
user page says to keep a loop close to the wire at high frequencies and
names the half cell
([outputs](../project/outputs.md#voltage-and-current)).

### A conformal edge on the grid's last node

**Seen in** the GUI: meshing a coaxial line inside metal walls at the
default resolution crashed the 3D mesher with an index one past the
grid's end.

**Cause:** the conformal walls' caps look at the four H faces around a
cut E edge. They left out the face below an edge on the first node, but
not the one above an edge on the last: with a metal wall and no PML
there, a cell the dielectric cut next to the wall reached past the grid.
The finer mesh of the coax tests put no cut cell there.

**Fix:** an edge on either wall of the grid lists only the faces inside
it. A test meshes the coax at the default resolution.

### GPU tests that passed without a GPU

On WSL the GPU solvers found only llvmpipe and refused it, and their
tests, which skip without a GPU, passed without running. wgpu hides
Vulkan drivers that are not conformant, and WSL's, Mesa's Dozen (Vulkan
on Direct3D 12), is one. The solvers now read wgpu's environment
variables, so `WGPU_ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER=1` brings the
GPU back; check that a run names the adapter it expects. On WSL,
dropping wgpu's instance also unloads `libd3d12core.so` while its
thread-exit hook is registered, and the thread then crashes as it exits:
preloading the library (`LD_PRELOAD`) keeps it loaded.

### Threads that slept between a step's loops

**Seen in** the 3D FDTD on 16 threads: a grid of half a million points
stepped its fields in a millisecond, yet each of a step's parallel loops
waited about as long again. Its workers spun a few microseconds after a
loop and then slept, and the serial work between loops (the plane
wave's corrections, the 1D grids, the recording) took longer than that,
so each loop first woke 15 threads, one after another.

**Fix:** the pool's workers spin for a millisecond before they sleep,
and the corrections find their 1D grids' points once per run. The
kernel took a quarter less time; the results are bit for bit the same.

### Setup that outlasted the run

**Seen in** the 3D FDTD on a GPU: of an 11 s run on 2.5 million points,
the GPU stepped for 2 s. Meshing took 7.7 s: the conformal walls'
search sampled every face near any object, conductor or not, on one
thread, and the averaging probed 27 points of every cell inside the
background's box. Opening the GPU took another second on WSL, most of it
finding the adapter, and each run of a solve opened it again.

**Fix:** the walls look only near conductors, on every thread; a cell
whose probes all lie in one untransformed box takes that box's material
without probing; the GPU opens once per solve, on its own thread while
the grid is built. The same run takes 3 s, its grid and results bit for
bit the same.

## Project model

### Regions on the domain's edge

A monitor region written to end at the domain's edge was refused as
outside the domain when its expression rounded a hair past it, as
`10 * (0.1 * 3) / 0.3` mm gives 10.000000000000002 mm. The domain's
containment check (`Bounds::contains`) now lets a point lie past a face
by 10⁻⁹ of the box's size and still count as on it; probes and port
positions share it. The solvers already picked the grid nodes within a
region with a small slack, so nothing changes there
(`a_box_holds_points_on_its_faces_but_for_rounding`,
`monitor_regions_lie_in_the_domain`).

## Results

### S-matrices must list every array

A run of the waveguide iris filter on the GPU panicked with "one dataset
per array" in `odezva-solver/src/files.rs`. An S-matrix's `arrays()`
left out its `reference_phases`, which `map` visits, so the files and
the arrays no longer paired up. `arrays()` now lists them in the order
`map` visits them, guarded by
`s_matrices_list_every_array_in_the_order_map_visits_them`.

### Compressing large datasets

The runtime and editor compress responses (tower-http, gzip and br).
For a large monitor this dominates loading: one 800 MB field component
took 0.5 s uncompressed, but 13 s with br and 59 s with gzip in a release
build (100 s and 244 s in a debug one). A field over time with no time
step stores every frame: 2.4 GB for the dielectric lens's three
components, which the GUI then also had to hold in memory.

**Fix:** the job service no longer compresses `application/x-npy`
(JSON still is), and the GUI fetches a series a few frames at a time,
with its color scale from a separate `extent` request (see
[GUI](gui.md)). Ten frames of one lens component now take 15 ms, the
extent of all three 1.4 s.

That monitor had also stopped silently: its cap of 10⁸ values counted
points but not components, so it took 2.4 GB, and it reached the cap at
3.56 ns while the run went on. The cap now counts components (800 MB at
most), and the job's warnings name a monitor the cap cut short, or one
over 1 GB.

## GUI

### Grid items that will not shrink

A grid or flex child keeps its content's minimum width by default, so a
`<select>` with a long option ("Electric wall (PEC)") pushed the domain's
face cards past the side panel beside the canvas. The fix pairs
`min-w-0` (and `minmax(0, 1fr)` columns) with a container query, so the
cards stack in one column when the panel is narrow rather than shrink
until their options are cut off.

### 3D projects read as 1D

The geometry form, the transform form and the project bar tested for 2D
and took everything else for 1D. A 3D project's form called the 1D-only
`zRange`, which threw "1D shapes are boxes" inside a reactive block; that
stopped the form from showing and the view's selection from updating.
Each now names all three dimensions; check for `'three'` wherever a
component branches on the dimension.

### Square conductors on field maps

Field maps cleared a conductor's pixels by the material of the nearest
grid point, so on a coarse mesh a sphere showed as a square hole: every
pixel nearer to a node inside it was cleared. The maps now take each
pixel's material from the geometry, cut by the map's plane, and the grid
points' materials only for blending, so a conductor keeps its shape and
the field reaches up to it.

### Traces drawn with their seams

A path is drawn as the union of its parts, a band along each stretch and
a disk at each bend and round end, filled by the nonzero rule. Stroking
that path outlined every part, seams and whole circles inside the trace
included, and the even-odd rule, which the canvases used for rings,
punched holes where parts overlap. The canvases now fill by the nonzero
rule (ring and polygon holes turn the other way, so they stay out) and
stroke only the edges of the union: those whose outer side is outside
every part.

## Development

- `scripts/dev.sh` started as a background job (`&`) ignores SIGINT;
  stop it with SIGTERM.
- Debug builds are far slower than release ones for anything numeric,
  compression included: `scripts/dev.sh --release` runs optimized
  builds.
- `cargo run -p <one package>` after a build of several packages builds
  that package again: cargo resolves the dependencies' features per
  build, and one package alone asks for fewer (`serde_json` without
  `float_roundtrip`, `tower-http` without `trace`), which is a different
  build. In release, with full LTO, that took two minutes per service,
  and the services waited for each other on cargo's build lock, after a
  debug build that `bun run dev` started for the API specs. `dev.sh` now
  builds once and runs the programs from `target/` directly, and writes
  the specs with them.
- Bun's test runner cannot load `three-bvh-csg` (a CommonJS build that
  `require`s three's ES module): a module the tests import must not
  import `solidMeshes.ts`, even through another module. Shared plane
  geometry lives in `shapes.ts` and `contours.ts`, which import no
  three.js.

## An energy balance that counted the stored energy twice

An extrapolated run completed each port's energy with the fitted modes'
tail, the energy the port would still take away after the stop, and
the balance then also took off the energy stored at the stop. That
energy is where the tail comes from, so it counted twice, and the
residual came out as minus the stored energy. The balance's totals now
all stand at the stop; the spectra are still completed.

## A port's path moves the mesh it measures on

A coaxial port's line impedance came out 72.41 Ω from a voltage path
and 72.74 Ω from a current loop, yet exactly the path's value from both.
It is no bug: on one mesh a TEM mode's V·I is its unit power exactly,
so V/I equals V². The loop alone ran on another mesh, since the mesher
puts lines through a path's ends and a loop adds none. Compare
definitions on one project with both, as the run's 5 % warning does.

## A subtracted window that shorted the line

A PEC bar with a window subtracted should run exactly as the two plates
around the window. First it differed by 0.02 in S: points on the
window's sides, which lay on mesh lines, were inside the plates but
outside the bar less a closed window. Taking out only the window's
inside then shorted the line completely: the window's top and bottom
lay on the bar's own faces, and kept a line of PEC across the window,
too thin to see yet on every node there. A boolean now holds a point
when its raw combination holds a hair away from it diagonally (a
billionth of its size): the closure of its inside, as the
[geometry](../project/geometry.md#booleans) page says. Probing along one
axis at a time is not enough: on a face two shapes only touch, the
probes along the face stay on it.


## Beveled box facets that covered a face twice

A beveled box's surface facets come from a grid on each face, each
point carried along the face's axis to where the line meets the
surface, found by bisection from the box's middle. With a chamfer, the
end faces came out larger than their whole rectangle. A line lying in
a chamfer's plane runs along the surface: the field there is zero up to
rounding, and the bisection's test (`≤ 0`) stopped such lines halfway
where the start test had let them in with a tolerance. Their triangles
then stood across the box. Both tests now take one tolerance. Where a
side's triangles end is decided by the normal at their middle (a face
takes what faces it most, ties going to the lowest axis), else the
strips between two cuts are counted on both sides.

## Copies that all took copy 0's value

The runtime keys each entry by the copy indices it uses, so that copies
whose used indices agree share one program. At first it read the used
indices from the engine's evaluation cache, which only holds them after
the engine has evaluated; a runtime built from an engine just loaded
found none, keyed every copy as copy 0 and gave all of them copy 0's
value. It now reads them from the expression's dependencies, which
come from its syntax and parameters and need no evaluation.

## Jobs that lost a copy node's fields

A job runs on a snapshot of the project that keeps only the expressions
its fields use. A node gave those of its transform and, for an object,
its shape; a copy node's steps, counts and origin were left out, so a
job with one stopped when the model read them. A node now gives every
field of its kind, which also brings copy nodes into unit rescaling. A
solver test runs graded loads in an array.

## A joint run that asked for S-parameters

A run of drives together excites no port alone, so it has no column of
an S-matrix. The model leaves the S-parameter outputs' port checks out
of a joint setup, yet the solvers still built every S-matrix after the
runs, and a joint run in any project with S-parameters failed with
"terminal … was not excited". The job now builds S-matrices only when
each port runs alone; a joint run gives active S-parameters. A 1D test
runs two ports together with an S-parameter output.

## A thin wire that drifted with the cell

A thin wire can carry its radius two ways: by the H faces beside it,
whose edges along the wire weigh 2/ln(Δ/r) in Faraday's law, or by
scaling μ on those faces and 1/ε on the radial edges out from its nodes
by ln(Δ/r)/ln(Δ/r₀) (Holland). Both hold the wire's own edges at 0. The
second, tried first here, put a 150 mm dipole of 0.1 mm radius at 0.82,
0.89 and 0.92 of c/2L at 20, 40 and 60 cells per wavelength; the first
puts it at about 0.90, 0.92 and 0.93, and keeps a fixed cell's resonance
rising as the wire thins, as the theory has it. The solver used the
faces until they grew on staircased wires; it now scales the materials,
with the free ends' edges too (see [A staircased thin wire that grew and
lost its helix](#a-staircased-thin-wire-that-grew-and-lost-its-helix)).
Short cells at the wire's ends, tried to keep its length, moved nothing
worth their cost and were dropped.

## A KiCad board that lost a parenthesis

KiCad 9 writes some files with a list whose opening parenthesis is
missing, as `(zone … (curved_edges no)filter_ratio 0.9)` in its own
demos: the atom right after a `)` was meant to open a list. The reader
opens one there, which the next `)` closes, rather than refusing the
file. Two more traps in the format: y points down, so the board turns
it up; and a pad's angle in the file is its own on the board, the
footprint's turn included, while its offset is in the footprint's
frame.

## A board's port refused by its own dielectric

A port from a pad to the ground under it crosses the board's dielectric,
and a dielectric with a loss tangent is dispersive: its points take the
3D FDTD's general update, which an element's edge cannot join, so the
run of any such board failed. The edges of ports, elements and wires
now take the dielectric's ε and σ at the band as a fixed update and
leave its dispersion out, one edge each against the device's own
update, and the run warns of it. A material that varies in time or is
nonlinear still stops the run there.

## Mesh rays that grazed every edge

A point is inside a triangle mesh by how many triangles a ray from it
crosses, and a ray along an axis through a cube's center runs along the
diagonals that split its faces into triangles: it meets each diagonal's
two triangles at their shared edge, where counting both, or neither,
gets the parity wrong. Every axis ray from that point does. The test
first measured how near a ray passes an edge against the edge's whole
line, so a face seen edge-on, whose projected edges have no length,
counted as grazed by every ray; it measures against the edge as a
segment now. A grazing ray moves aside by a hair, in a few directions
of irrational ratios, until it passes clear.

## Bevel facets kept by which way they faced

A beveled boolean keeps the facets of its operands that still lie on its
surface. The first test kept a facet where the point a hair behind it
was inside and the one a hair in front was outside, which needs every
facet's normal to point out; a box's facets on its lower faces do not
promise that, so half a beveled box went missing. A facet now stays
where the two points differ, whichever way it faces, as the boolean's
own facets were already chosen.

## A cross-section that held its walls at ε = 1

A tilted port's cross-section held its conductors' edges with ε 1.0,
not ε₀, so the plane's largest ω²εμ came out 10¹¹ times too large, and
every mode fell within the tolerance that groups degenerate modes into
one: the solver averaged them all. Held edges take ε₀.

## A coaxial line with no TEM mode

The tilted cross-section first held E edges and nodes each by where
they fell. An edge held beside a free node leaves that node's charge
out of Gauss's law, and the coaxial line lost its TEM mode. An edge is
held only where both its nodes are in a conductor, as on the main grid.

## A line that drifted out through the PML

A tilted port's |S11| grew with the PML's depth, to 0.6 at 48 cells. The
PML extended the face's materials straight out along the normal, so the
slanted line ended in a step at the face. Extending them along the line
fixed that, but the line then drifts sideways as it goes, out of the
port's rectangle, where the PML cuts it; the solver now refuses a port
whose line leaves its rectangle within three quarters of the PML.

## Opposite ports with opposite signs

Two tilted ports on opposite faces lay their cross-sections with axes
a = n̂ × d̂ and b = d̂ × a, and the face normals point opposite ways, so
the solver's eigenvector came out with opposite signs, and S21's phase
off by π. Tilted modes are signed by their field: a clear mean along a
face tangent, else pointing out from the power's centroid, else the
peak. The first thresholds were so small that staircase noise decided
them.

## An array endpoint that lost its JSON

Three job-service endpoints answer an array as JSON, or as a NumPy file
when asked, and their handlers listed the two as two `200` responses. An
OpenAPI document keeps one response per status, so the second replaced
the first: the document, and the GUI's client generated from it, said
they answered NumPy only. MCP's coverage test caught it, refusing a tool
whose only answer was binary. One response with both content types,
`content((Array = "application/json"), (Vec<u8> = "application/x-npy"))`,
says what they do.

## A tag that missed what was in its group

The GUI's `isInside(details, node, group)` walks the chain of groups
from `node` up, so it starts from a group: given an object's own id, it
found no group and answered no. A setup leaving out a group's tag showed
the group as left out and its object as kept. Leave-out by group always
passed the object's `parent`; by tag, the first version passed the
object. `within` in `tags.ts` checks the node itself and then starts
from its parent, and the test puts an object, not a group, in the
tagged group.

## An S-matrix column cannot be referred alone

Referring S to reference impedances other than the ports' own,
`S' = C (S − Γ)(I − Γ S)⁻¹ C⁻¹`, takes the whole matrix: each column of
S' depends on every column of S. A part of a split job that ran one port
would refer its one column wrongly, and quietly, wherever the reference
differs from the port's impedance (50 Ω on a 377 Ω line). A part keeps
its columns unreferred, marked by `driven`, and the join refers the whole
matrix; the test refers to 50 Ω for that reason.

## A part that ran every excitation

A part of a split job ran only its excitations in process, but each part
run by a solver program ran them all: the job service sends the program
the project and the setup, and the part's `excitations` were not among
them. Both parts then had every S-matrix column and the join refused
them ("parts 1 and 2 both ran terminal e0m0"). The test solver and the
1D tests ran in process and could not see it; only a split 3D GPU job
through a job service did. `SolverInput.part` now carries them to the
program, and `a_program_runs_only_a_parts_excitations` runs a part
through the 1D program.

## Local time steps that grow in narrow bands

The [FIT experiment](fit-subgridding.md)'s local time stepping (Diaz and
Grote's LTS-LF) was stable with two substeps at 0.9 and 0.7 of the
fine step but grew by 10⁶ every thousand steps at 0.8: the plain scheme
has narrow bands of unstable steps, which no bound on the coarse cells
predicts. Each candidate step is now tried first, from random fields
for 800 steps, and the largest one that stays bounded is taken; a run
still reports its probe's growth.

## A field that swings is not one that grows

That trial first called a candidate unstable when the fields' plain norm
rose past three times its start. Near its limit an energy-conserving
leapfrog lets the norm swing by more than that without growing, and
voltages of fine and coarse cells differ in scale, so every candidate
with four or more substeps failed and the cheapest stable one was
missed. The trial now compares the largest M_ε-weighted norm over the
second half of its steps with that over the first: an unstable mode
grows exponentially, a stable one does not.

## Fixpoints cascading through nested boxes

A box's inner lines were moved onto objects' bounds (fixpoints) where one
fell in a cell, leaving cells down to 0.4 of the step. A deeper box
divides each such cell again, so the smallest cell shrank at every level:
0.006 mm under 0.014 mm steps, and the time step with it. A fixpoint now
becomes a line with the cell's other lines spread evenly on its two
sides, as the smallest is largest, and not at all below half the step.

## A replayed element that kept the GPU's E

On a GPU, the elements' engine replays each step on the CPU from the E
the GPU gathers, and needs the sheet's E before the step, which it keeps
from the fields. Kept after the step's gathered values were put in the
fields, it would take the GPU's E after the step wherever a probe reads
a device's edge, and its books would drift from the GPU's. The sheets'
E is kept before the gathered values go in, where the fields still hold
what the last replay left.

## `varying` is a WGSL keyword

A shader parameter named `varying` failed the GPU's pipeline at
creation, for every 3D GPU run, not only those with elements: WGSL
reserves many words it does not use yet. The parameter is `moving`.

## Corrections that share a point, on a GPU

The CPU adds a Bloch-periodic run's corrections one after another, and
the list may name one point more than once. Run one invocation a
correction on the GPU and two would add to the same point at once, and
one sum would be lost now and then, which no test at a single angle
need catch. The GPU's corrections are grouped per target point, as the
plain plane waves' always were, so each point has one invocation that
adds all its terms.

## Every point's datasets share their names

A sweep's points run the same outputs, so their arrays have the same
dataset names. Copied into the sweep job one after another, each would
overwrite the last point's. Copied arrays are renamed `p<point>.<name>`;
an array left on its point's job keeps its name there, and its location
records it in `dataset`, so reading it asks the point's job for the
original name.

## A simplex clamped to its bounds collapses

Nelder–Mead clamped into its parameters' bounds lost a dimension
whenever a reflection crossed one: several vertices landed on the same
face, the simplex went flat, and it stopped at the edge far from the
minimum (Rosenbrock from a corner). The simplex now moves freely in
coordinates of its own, which are folded back into the box as a
triangle wave before a point runs; a point told back that matches the
folded one keeps its unfolded coordinates.

## One schema for two types of one name

Goals take `parameters` of the network's `NetworkParameters`, and the
generated GUI client got two schemas of that name, from two crates'
derives. The field's schema is written inline instead.


## A grid grows to its widest line

The job panel is a CSS grid, whose column is as wide as its widest
content unless told otherwise. A study's long progress message widened
it past the panel, and the cost chart, which takes the width it is
given, kept it wide after the message had gone. The panel's grids have
one column of `minmax(0, 1fr)` (`grid-cols-1`), so text truncates and
the chart follows the panel.

## A part loses what its spec does not carry

Two things a split part's spec holds never reached the solver. A part's
spec was built without the parameter `values` of the spec it came from,
so a split point of a sweep ran the project's own values; and the line a
solver program reads on stdin carried the project, the setup and the
excitations, but not the band slice, so every band part of a 2D or 3D
job solved the whole band and the join doubled the frequencies. The 1D
tests run their solver in process and did not see it. A part now keeps
the values, the solver input carries the band, and a test runs a band
part through a solver program.

## A thin layer next to coarse cells

A flex RFID tag, copper traces on 50 µm of polyimide, did not converge:
from 60 to 300 cells per wavelength the antenna's reactance at 866 MHz
rose from 88 to 134 Ω and still moved. The mesh lines across the film
were −0.05, 0 and 3.06 mm: a 0.05 mm cell beside a 3 mm one, against a
`max_grading` of 1.5. Grading grew cells away from the regions a
material asks to refine, but two breakpoints that close are no such
region, so nothing graded away from them, and the field around the
traces, which changes over a trace's width, had one cell above them.
Every close pair of breakpoints is now a region of its own size, and
cells grade away from it. The tag then agrees within 0.3 % from 30 to
120 cells per wavelength. Guarded by
`cells_grade_away_from_close_breakpoints`.

## An optimizer exploits the coarse mesh

A coupled-loop RFID tag optimized on 30 cells per wavelength pushed its
loop-to-radiator gap to the 0.2 mm bound: the coupling across a gap is
what a coarse mesh gets least right, and a search goes wherever the
mesh's error flatters the cost. That time the fine mesh agreed within
1 dB, but nothing checked it. An optimization may now verify its best
points on a setup it trusts and correct the others by the difference
([Verified optimization](verified-optimization.md)). Guarded by
`a_study_verifies_its_best_points_and_corrects_the_others`.

## A slider that rebuilds the whole 3D scene

The 3D view rebuilds its scene (every body, board and imported mesh)
when anything drawn changes. The mesh plane's slider was one of those
things, so each step rebuilt everything, and dragging it stalled on a
real model. The plane is now a layer of its own, rebuilt alone by its
own effect. Anything that moves often belongs in its own layer.

## A beveled boolean's inner faces off the mesh

A base with a filleted post had no mesh line at the base's top face: the
mesher put lines at a boolean's operand faces only when the outline
listed several shapes, and a beveled boolean's outline is one node over
them. Its cells then straddled the face, and the cell layer under it
sampled half vacuum. The mesher now walks into beveled booleans for
operand faces, curvature and metal edges alike. Guarded by
`a_beveled_booleans_operand_faces_lie_on_mesh_lines`.

## Large arrays in a deep Svelte state

The beveled booleans' surfaces (900 000 numbers) were kept in a deep
`$state`, which wraps every element in a proxy: each scene rebuild read
them through it and froze the page for 5 s. Fetched geometry and meshes
now sit in `$state.raw`, replaced whole on change.

## Holes where a bevel meets a face

A beveled boolean's surface was its operands' face triangles, kept or
dropped whole by whether the bevel cuts their middle away, plus the
bevel's strip. Along the strip's edge on a face, whole triangles left a
sawtooth of holes, which the 3D view showed as jagged outlines (three's
`EdgesGeometry` outlines every edge with one triangle) and, up close, as
gaps. A face triangle the bevel crosses is now cut where the inside test
turns along its sides, found by bisection, so the face ends on the
bevel's tangent line. The view also outlines only edges between two faces
at an angle, since the cut and the strip still meet without shared
vertices. A test checks that a plate's top reaches a fillet's foot all
round.

## Kept mesh lines split when fed back as breakpoints

The first idea for a fixed mesh was to pass the start's lines to the
mesher as extra breakpoints. The mesher turns every gap between
breakpoints narrower than its targets allow into a target of its own,
which then grades its neighbors; a kept cell next to a smaller one is
allowed less than its own width at its edge, its cell count rounds up to
two, and lines split all along the axis. The kept lines now bypass the
fill: `fixed_mesh_lines` keeps them as they are, adds the breakpoints,
and fills only cells larger than the targets allow, so the start's
values give back the start's mesh exactly (tested in the grid and the 3D
mesher).

## A job spec field lost on the way to a solver program

The fixed mesh's `mesh_lines` passed every test, yet a live optimization
meshed its points as usual. A job service does not forward the job spec
to a solver program: it sends one rebuilt from the solver input
(`SpecRef` in the worker), field by field, and the new field was not
among them. Tests run solvers in the same process, which never crosses
that boundary. A field a solver reads from the spec goes into `SpecRef`
too, and a worker test checks that what a program reads keeps the mesh
lines.

## A new study deadlocked with a running one

Rerunning a study right after starting it hung. Opening a study took the
job queue's lock and, inside it, the studies' lock. A running study's
thread does the opposite: it holds the studies' lock while it queues its
points, which takes the queue's. Two studies at once could each hold
one lock and wait for the other. Opening a study now takes the studies'
lock first and releases it before taking the queue's, so the two
locks are always taken in the same order.

## Clicks on a chart never arrived

A click handler on a chart's container saw nothing: uPlot handles
clicks on its overlay and stops them there. Handlers of clicks on a
chart listen in the capture phase.

## A blank geometry view over a masked array

The geometry view stopped at "Loading…" with a Svelte
`each_key_duplicate` error once a mask left copies out. The outlines of
left-out copies were keyed by their node and their place in its body,
but every left-out copy is a body of its own with the same node, so
the keys repeated. Each outline's key now holds its body's place in
the list too.

## One mask, two costs

A genetic run scored one mask at 0.11; the next run, started from that
mask, scored it at 0.25. Its mesh had changed. The fixed mesh of a
masked array took the faces of every copy there, and with every copy
there no two copies meet only at a corner, so the 0.3 mm squares that
join such corners were left out. Each mask's squares then added lines
of their own, and the mesh moved with the cells: on a coarse mesh,
by 0.8 dB at the band's edge. `mask_planes` now holds a square's faces
at every inner face of the lattice. Mesh-sensitive costs also
show that the mesh is too coarse for the goal: verify on a finer one.

## Undo that left an array's cells

Undoing a change to an array's cells, or to **Copy excitations**, did
nothing, and undoing an array's deletion brought it back with every
copy there. The GUI turns a node back into a request field by field,
and those fields came after it was written. Copy nodes now send both.

## Four workers on one GPU

An RFID tag optimization on a job service with four workers on one RTX
3090 scored a point every 93 s, while one run alone steps in 29 s. Its
3D runs each fill the GPU, and four contexts sharing it switch between
each other: together they made 1.1 billion updates a second against 3.1
for one run alone. Timing a run alone, then two at once, showed it (67 s
for two). Solvers now say how their runs use a GPU (`gpu` in their
description, `whole` for the 3D one), and the job service starts a
`whole` job only on an idle GPU, so the workers can stay at four for
small 2D runs.

## Slivers in a kept mesh

The same RFID tag point ran 205 745 steps on its own mesh and 591 313
in its study, which kept the start point's mesh. A kept line gave way to
a moved edge only when closer than the minimum cell, here 0.02 mm for
the tag's 50 µm film, so cells of 0.025 mm stayed beside the moved
traces and cut the time step from 0.156 to 0.056 ps. Comparing the two
meshes' smallest cells per axis showed it. A kept line now gives way
when closer than half its own cell, and the point's kept mesh has the
time step of its own.

With both fixes, the 3D runs one at a time and no slivers, 18 points of
that study took 556 s, 31 s a point, against 93 s a point before.

## A film's line was all that refined the traces

On the RFID tag, the 50 µm polyimide film under the traces put a mesh
line 50 µm below them, and grading from that cell gave the z cells
beside the traces 0.05–0.1 mm. Averaging the film into the cells
instead (`thin_layers`) left z cells of 8.6 mm on each side of 1 mm
traces, since nothing else refined along a sheet's normal: the port then
saw 1 + 40j Ω instead of 57 + 106j Ω. Comparing the z lines of the two
meshes showed it, and so did a run without the film at all. Sheets and
flat conductors now ask for cells of their narrowest width over
`sheet_cells` beside them along their normal. With 2, the tag's
impedance at 866 MHz is 54 + 103j Ω, against 56 + 108j Ω with 8; with 1
the reactance drops to 97 Ω.
With thin layers and sheet cells at their defaults, the time step grew
from 0.148 to 0.316 ps at a similar cell count, and the same 18-point
study took 195 s, 11 s a point, against 556 s.

## Specks on a face that lies on the mesh plane

With the mesh shown, the 3D view cuts away the half of the model on the
camera's side of the mesh plane. A face lying on the plane itself, such
as a board's top under its traces, was kept by a slack of a millionth of
a unit, and the clipping test's float error, which grows with distance
from the camera and differs between GPUs, cut it in dark specks that
crawled as the view turned. The slack is now 10⁻⁴ of the model's size,
but never more than a tenth of the nearest mesh line's distance, so that
nothing beyond the next cell comes back.


## A fine box as large as the domain

The first subgridded run of a dipole was not subgridded: "the model with
its margin reaches the domain's faces". The fine box spanned every
object, and projects fill their domain with a box of vacuum, the
background's own material, so the box was the whole domain. The box now
leaves out objects of the background's material, which change nothing
in the grid.

## Local time steps that hold or lag the surface

**Symptom.** A fine box substepping p times within the coarse grid's step,
with its hanging voltages held at the coarse surface's last value (or
interpolated in time) and the coarse surface taking the fine pull
averaged over the substeps, does not keep an energy. A pull lagged by a
step anti-damps the surface.

**Cause.** The coarse surface's energy pairs its pull with
(eⁿ + eⁿ⁺¹)/2, while the fine box's pairs it with the voltages it was
held at. These match only if they are held at P (eⁿ + eⁿ⁺¹)/2, which
depends on the pull itself.

**Fix.** Solve for eⁿ⁺¹ on the surface each coarse step and hold the
hanging voltages at P (eⁿ + eⁿ⁺¹)/2. Average the pull by the trapezoid
rule from the half step before the first substep. The energy is then
kept to rounding at the coarse grid's own limit
([phase 4](fdtd-3d-subgridding.md#phase-4-local-time-steps-the-prototype)).

## An empty surface current on a sheet

**Symptom.** A surface-current monitor on an RFID tag's copper, drawn as
zero-thickness sheets, stored no facets at all.

**Cause.** A facet carries current when one side is a conductor and the
other is not. A sheet has no inside: both of its sides lie outside it,
so every facet was dropped.

**Fix.** A flat conductor's facets carry the current on each face whose
side is not a conductor, once per face, unless a later sheet covers the
spot.

## A field that shows as one flat color

**Symptom.** An E field near a chip's feed gap showed as a flat field
with a dot at the gap, though it was fine: 25.7 kV/m at the gap against
a median of 42 V/m.

**Cause.** The automatic color range, the arrows' lengths and the field
lines' colors all took the peak, so one spike set the scale for the rest.

**Fix.** They take the 99th percentile of the magnitude: the strongest
hundredth saturates at the top of the scale. Arrows may also be sized by
level in dB, which shows 40 dB of the field at once.

## A player that stalls in 3D

**Symptom.** Playing a field's phase with an isosurface or field lines
ran at about one frame a second on a 150 × 84 × 63 grid.

**Cause.** Both are rebuilt for every phase, and their loops built small
arrays and closures for every cell and step.

**Fix.** Write the loops with typed arrays and plain numbers, and keep
each phase's finished geometry, so the second time round it is drawn
from the cache. The 2D cut draws at a coarser raster while it plays.
Even so, field lines took 0.3–0.5 s a phase: they are made in a worker,
the last staying on the view until the next is made, and isosurfaces
share their corners along grid edges instead of merging vertices.

Isosurfaces still lagged the player by seconds at first: each phase's
values were worked out on the page's thread and copied over, a map keyed
by node pairs found shared corners, and only the phase shown was made.
The worker now holds the field and works out the values, shared corners
sit in arrays per grid layer and edge direction, two layers kept, and
the period's other phases are made ahead: about 40 ms a phase instead of
300–400 ms.

Field lines spent most of their 0.3–0.5 s a phase choosing seeds, not
tracing: every node strong enough to seed was sorted by strength, some
800,000 of them, and each tried in turn, though a few dozen lines rule
out nearly all. Only the strongest node of each block a passing line
marks is a candidate now, the seed blocks two such blocks across so
each lies in one; and the lookups along a line start from its last
cell. A phase takes about 100 ms, and a few workers make phases side by
side.

That still left a period at about 3 s, with each phase taking 150–350 ms
in the browser and 60,000–100,000 segments. A few lines were trapped:
along a conductor's edge, or at a node of the field, they circled or
turned back and forth in tiny steps until the 2000-step cap, and the
step, a share of the cell's shortest side, was tiny wherever a thin
board layer flattened the cells. Now a step crosses a share of the cell
along the line's own direction; a line stops after three lengths of the
box or when it keeps to one spot; points on straight, even stretches are
left out; and the field is filled into its array in one loop rather than
a call per node. A phase takes about 80 ms with about 1,500 segments,
and a period is ready in about 1.2 s.

## A ferrite that lost its edges in a periodic cell

**Symptom.** A ferrite slab filling a periodic unit cell, biased along
the wave, missed the analytic field by 0.35 in the circular polarization
whose μ was 0.21, and the error shrank only about as fast as the cells.

**Cause.** A ferrite point takes the other components of m and h from
its four nearest points of each, found by stepping the array index. At a
periodic axis' end that step lands on a ghost, which copies the far side
but is no ferrite point, so the edge columns took half the coupling. Their
share of the cell shrinks with the cells, hence the slow convergence.

**Fix.** The neighbor across a periodic end is the point its ghost
copies. The same slab then misses by 0.017.

## A bright fringe around metal in the fog

**Symptom.** The fog glowed in a thin shell around every conductor, where
the field is in fact weak.

**Cause.** Conductor nodes were marked by a reserved top value in the
same texture channel as the field. Linear filtering blends that value
into the samples beside the metal, which then read as strong field.

**Fix.** Mark conductors in a channel of their own and end a ray where
that channel, filtered, passes one half. The field channel holds a clear
value there.

## A time monitor that looked empty

**Symptom.** A field over time of an RFID tag's whole volume showed planes
of one flat color and no fog, while the same field at a frequency showed
the tag's lobes plainly.

**Cause.** A snapshot's color scale tops out at the 99th percentile of its
values, but a series' took the largest value of any frame, read from the
job service's extent so the scale holds still as it plays. At a thin
conductor's edge a few nodes reach a hundred times the field elsewhere
(25 kV/m against a 99th percentile of 230 V/m), so everything else sat in
the scale's middle.

**Fix.** The extent also gives each array's 99th percentile of |value|,
and the magnitude's, counted in one pass in a histogram of 64 bins an
octave (by the exponent and six mantissa bits of each value), so no frame
is sorted or held. A series' color scale tops out there, as a snapshot's
does.

## Lossless modes the resonance fit left out

**Symptom.** In the validation's empty PEC box (`c01`), the resonances
of a probe that rang with three modes, at 8.375, 9.754 and 10.595 GHz,
came back as the first alone, with a residual of 0.48.

**Cause.** The fit keeps the roots of its prediction polynomial inside
the unit circle as modes. A lossless mode's root lies on the circle, and
rounding put two of the three outside it, by 9·10⁻¹² and 4·10⁻¹¹.

**Fix.** A root up to 10⁻⁸ outside the circle is a mode too; its decay
rate is then of either sign and too small to tell from 0, so its Q is
very large. The extraneous roots lie further out. Guarded by
`lossless_modes_are_all_found`.

## A filled line its own ports refused

**Symptom.** In the validation's coaxial line (`c10`) filled with ε_r 2.1
up to both faces, the 3D FDTD refused its waveguide ports: "the structure
changes between the z_min face and the port's measuring plane". The same
line in vacuum ran, as did the filled one with `subpixel` 1.

**Cause.** The check compared every E point's medium on each plane from
the face to the measuring plane, those held at 0 inside the conductors
too. With the materials averaged, a held point on the face took the
vacuum's ε and the same point inside the line the filling's, though a
held point's coefficients are never used.

**Fix.** Only the free points' media must match. Guarded by
`a_filled_coaxial_line_crosses_its_ports`.

## A wall another object's face cut lost its loss

**Symptom.** In the validation's WR-90 of copper (`c46`), the guide built
as air cut out of a copper block lost nothing at the default `subpixel`
4, against 0.1027 dB/m when built as four copper slabs. With `subpixel` 1
it lost 11 % too little, and its cutoff fell from 6.555 to 6.285 GHz.

**Cause.** A point on a face two objects share is the later object's, so
the guide's walls on the mesh lines were the air's. Conformal walls: the
copper beside each wall is a strip of no area, so the step's cap closed
the E edge on the wall. That moves the wall onto the edge, but the face
in front, which then holds the wall, looked for its conductor only along
that edge, found air and took no surface impedance; its wall length came
from the uncapped edges too, and was 0. On a periodic axis' first node
the cap was skipped, as the edge seemed to have three faces. Staircase:
the wall's E stayed free, so the metal began a node further in.

**Fix.** A cap keeps the strip's conductor, which the face in front takes
when its own edges show none, and the wall's length comes from the capped
edges. An edge on a periodic axis' first node has its fourth face a
period back, and its copy on the last node shares its cap. On the
staircase a point on a conductor's face counts as in the conductor, so
the face's E is held and its edges into the metal join it; the lossy
wall finder looks a hair beside the edge too. Guarded by
`a_lossy_metal_face_another_object_cuts_keeps_its_loss`.

## A Bloch cell's PML that sent steep waves back

**Symptom.** In the validation's εr 4 slab in the 2D Bloch-periodic cell
(`c17`), oblique incidence missed: at 45° TE |T| was 0.725 against
0.779, at 63.4° TM (Brewster's angle) |R| was 0.335 against 0, and the
errors grew as the mesh was refined. Normal incidence and an empty cell
were exact. Moving the slab 17 mm further from the open faces moved |T|²
from 0.540 to 0.692 (0.607 expected): what the slab scattered came back
off the PML.

**Cause.** A Bloch run's PML takes a matched loss, the same rate for E and
H, so that fields evanescent along its normal, as guided modes below
their cutoff are, cannot slowly grow in it. Such a loss is matched at
normal incidence only. It was 2 % of the PML's σ, which grows as 1/h:
at 160 cells per wavelength its rate reached 1.6 ω at the PML's back,
over only 12 cells, and steep waves reflected strongly. An empty cell
never showed it, as nothing scattered reaches the PML there.

**Fix.** The loss rises to 4 % of ω_max per wavelength of the PML's
thickness, so it rises as steeply on any mesh and reflects alike: the
slab at 45° and 63.4° is within 2·10⁻³ of the transfer matrix at 40–160
cells per wavelength, its errors shrinking as the cells do. It still
keeps the guided modes below cutoff and a grating's evanescent orders in
hand. Guarded by
`an_oblique_slab_in_a_bloch_cell_stays_right_at_steep_angles_and_fine_cells`.

## A wire's foot the domain left a gap under

**Symptom.** In the validation's monopole (`c27`), a thin wire standing on
an electric z_min with no padding, fed across its lowest 1 mm, had the
right pattern (3.016 dB over the dipole, 3.010 by its image) but no
resonance: at the dipole's resonance it read −50, −174 and −500 Ω of
reactance at 20, 40 and 80 cells per wavelength, against 0. The same
wire on a PEC block resonated as the dipole.

**Cause.** The domain's box took each wire's points widened by its
radius on every side, its ends too, so the domain, and the electric wall
with it, began 0.5 mm below the wire's foot. The feed met the wall
across that gap: a series capacitance whose reactance grew as the cells
shrank.

**Fix.** A thin wire is its path, with no caps: each run widens the box
by the radius across it only, so a wire on a domain face keeps its foot
on the face. Guarded by
`a_wire_monopole_on_an_electric_face_resonates_as_its_dipole`.

## A face on a graded node that took half its dual cell

**Symptom.** In the validation's dielectric plug in WR-90 (`c09`), 12 GHz
|S11| was 0.1525, 0.1864 and 0.2011 at 15, 30 and 60 cells per
wavelength against 0.2147: first order. The same plug with uniform
cells converged at second order. A 1D Yee model on the solver's own z
lines, with exact dual-cell shares, converged at second order on the
graded lines too; one that rounded the faces' nodes' shares as four
samples do matched the solver to four digits.

**Cause.** A box face on a mesh line was no cut: the node's dual cell
was sampled at its own four points. On uniform cells the face lies in
the dual cell's middle and four samples split it exactly; where the
cells grade, the node sits off the middle (0.131 mm of air against
0.1 mm of plug), and the samples still gave half, so each face of the
plug was off by a share fixed per cell, which is first order.

**Fix.** With subpixel samples, a box face on a mesh line cuts the dual
cells it crosses as a face between lines does, so its node takes the
exact share; the staircase (subpixel 1) still gives the node its own
material. Guarded by
`a_slab_where_the_cells_grade_reflects_as_the_analytic_slab`.

## A lossy wall at an angle that lost too little

**Symptom.** In the validation's copper coax (`c10`) the walls absorbed
0.265 dB/m against 0.340, about the same at every mesh. A copper WR-90
turned 30° about its axis lost 9.4 % less than the same guide straight,
just what its broad walls' transverse H carries times 0.225.

**Cause.** A lossy wall's surface impedance enters each cut H face with
the wall's length across that face. Faces with normal u meet a wall of
normal n √(1 − n_u²) as often per unit of wall as faces square to it,
while H along u is tangential to the wall all the same, so each H
component took only that share of the wall's loss: 0.775 on the turned
guide's broad walls, 8/(3π) = 0.849 around a cylinder.

**Fix.** Each lossy wall's length grows by 1/√(1 − n_u²), n from the
conductor's first moment in a cube about the face, at most twice. Walls
square to the grid keep theirs exactly. Guarded by
`a_turned_lossy_guide_absorbs_as_the_straight_one`. Curved walls are
still about 11 % low in c10, for another cause (open).

## A lossy dielectric's loss overstated across its face

**Symptom.** In the validation's lossy sphere (`c52`, εr 41.5, σ 0.97 S/m
at 900 MHz, a loss tangent of 0.47) the absorption came out 16.5 %, 8.3 %
and 4.0 % high at 10, 20 and 40 cells per wavelength against the Mie
series.

**Cause.** A point a lossy material shared with another took its
permittivity as the harmonic mean across the face and the arithmetic
mean along it, but its conductivity always as the arithmetic mean. Across
the face, where D is continuous, the field sees the harmonic mean of the
complex permittivities ε − jσ/ω, whose loss is far below the plain mean
of σ: E across a lossy face lost too much.

**Fix.** Such a point now averages each material's complex permittivity
(and permeability) at the band's center, harmonic across and arithmetic
along, and takes the real part as its value and −ω times the imaginary
part as its conductivity. Without loss it is the old mean exactly.
Guarded by
`lossy_layers_across_e_take_the_harmonic_mean_of_their_complex_permittivity`.
The sphere now reads +2.3 %, still first order, as the lossless spheres
of c32 do (the averaging keeps only the tensor's diagonal).

## A thin wire's free end that rang half a cell long

**Symptom.** The validation's thin-wire dipole (`c26`, 142 mm, radius
0.5 mm) resonated at 0.941, 0.959 and 0.976 GHz at 20, 40 and 80 cells
per wavelength, against 0.9964 GHz from the moment method: low, and
rising by half a cell's worth with every halving. The same dipole cut
half a cell shorter at each end read 0.9990 and 0.9954 GHz.

**Cause.** A wire's end node sits in the middle of its dual cell. The E
edges across the wire at that node hold the charge the wire gathers
there, and the half of their cell past the end stored it as though the
wire went on: each free end acted half a cell long.

**Fix.** At a free end (one whose next edge along the wire is not held),
the E edges across the wire at the end's node take half their cell's
permittivity and conductivity. An end that a device (a port, source or
element) or another wire's run meets is not free: the first version
halved the cell where a helix began at its feed's top. Guarded too by
`a_wire_that_starts_at_its_feed_resonates_as_one_through_it`. Guarded by
`a_thin_wire_dipole_resonates_by_its_length_and_radius`, which now
compares three radii against the moment method within 2 % and the 60
cells per wavelength run within 0.5 % of the 40. The dipole now reads
1.0108, 0.9907, 0.9905 GHz.

## A port mode solve whose last retry lost the modes it had found

**Symptom.** A TEM port on a periodic cell, or the plane-wave ports of a
ferrite slab, refused to start on some meshes and not others: "the TEM
mode at 0° does not propagate at 10.440491 GHz, inside the band" on an
empty 10 mm air cell at 25 cells per wavelength, while 20, 30 and 40 ran.

**Cause.** The shift-and-invert solver retries in a space twice as large
when an attempt has not converged, and each retry's pairs replaced the
last ones. The two degenerate pairs nearest the shift converge slowly, so
it retried up to its fifth attempt, whose space of several hundred vectors
the dense QR gave up on after its 60 iterations; the values it had not
yet deflated, those nearest the shift, were dropped, and the solve
returned four far modes without the TEM pair.

Keeping the attempt with the smallest residual instead is not enough: on
the same cell with a patch's mesh lines, at 30 cells per wavelength, the
fifth attempt returned four far pairs that had converged to 3·10⁻¹¹, while
the right ones stood at 3·10⁻⁹.

**Fix.** The solver keeps the attempt with the most pairs, then the
largest Ritz values of (A − σ)⁻¹ (which never exceed the values they tend
to, so the largest are the nearest the shift), then the smallest residual.
Guarded by `a_periodic_cell_finds_its_tem_pair_at_any_mesh`.

## A GPU binding past the device's limit that aborted the solver

**Symptom.** A probe-fed patch on a substrate with a loss tangent, at
0.1 mm cells on the patch, ended "the solver process ended without a
result: exit status: 134"; the runtime's log held a wgpu validation
error, "Buffer binding 16 range 569109888 exceeds
`max_*_buffer_binding_size` limit 536870912".

**Cause.** The GPU solver checked the fields, the PML and the gathered
reads against the device's binding limit, but not its other bindings.
Every point of a dispersive material is a general point of 12 words, so a
lossy substrate's general points can be the largest binding of all; wgpu
handles a validation error as fatal and aborts.

**Fix.** Every binding is checked against the limit before the bind
groups are made, and the run fails with the binding's name and size.
Guarded by `a_binding_larger_than_the_gpu_takes_fails_the_run_with_its_name`.

## A staircased thin wire that grew and lost its helix

**Symptom.** The validation's axial helix (`c30`), a thin wire on 12
runs a turn, each staircased along the axes, radiated nearly linear
polarization (axial ratio 10–42 dB) with its largest lobe down or
sideways, at every frequency from 6.5 to 11 GHz, and |S11| read about
+130 dB: the fields grew. Run on, the helix diverged at about 155 ns, and
a zigzag wire of radius 0.01 mm through uneven cells at 50 ns, while
straight wires and zigzags on even cells did not.

**Cause.** Two. The H face inside each bend lies beside both runs, but
took the weight of whichever run came first, so the other's edge along
it kept the bare grid's: the early growth, and the helix's shape. Fixed
alone, the update still grew, 10× every 10 ns: Umashankar's thin wire
weighs only a face's edge along the wire in Faraday's law and leaves
Ampère's alone, so the update is not symmetric, and where the faces
around a node or a bend take different weights (uneven cells, bends) it
has growing modes. One weight per wire slowed it, no more. Splitting the
weight as √w on both laws made it symmetric but broke the charge's
conservation: every wire, straight ones too, rang on at a few percent of
its peak.

**Fix.** The wire's first ring of cells takes its capacitance and
inductance as materials (Railton, Paul, Craddock and Hilton, 2005): ε w
on the E edges at the wire's nodes, μ/w on every face those edges bound,
w = 2/ln(Δ/r). A free end's edge past it takes the end's weight too:
without it a dipole resonated lower the thinner it was (0.9066 of c/2L
at r = 0.1 µm against 0.9361 at 0.5 mm), the reverse of the moment
method, as the bare grid's end held too much charge; with it the dipole
reads as Umashankar's did, within 0.1 %. Only materials change, so the
update keeps its energy and its charge at any bend; each face takes the
least w of its edges, so none is stiffer than free space for w ≤ 1, and
past 1 (r > 0.135 Δ) the time step shrank by √w (since 2026-12-26 the
faces across the wire keep μ there and the next ring of axial edges takes
ε w, as Taniguchi, Baba, Nagaoka and Ametani do, at the full step). The helix is stable
over 200 ns and radiates as an axial helix, 11–13 dBi on its axis.
Guarded by `a_staircased_wire_in_a_closed_box_keeps_its_energy` (10⁷
over 60 ns before), and the dipole and monopole tests, which still hold.

An earlier try at material scaling, before the free-end fixes, drifted
with the cell (see [A thin wire that drifted with the
cell](#a-thin-wire-that-drifted-with-the-cell)); with them, a 0.1 mm
dipole reads 0.952, 0.949, 0.951 and 0.952 of c/2L at 20, 40, 60 and 80
cells per wavelength.

## A waveguide port beside a magnetic wall that took it for an electric one

**Symptom.** The validation's coupled stripline (`c14`) halved on its
plane of symmetry: with an electric wall there, the odd mode came out
right; with a magnetic wall, the even mode's half read the odd half's
impedance to five digits, 40.689 Ω against 66.2 Ω, and reflected nearly
all it launched (\|S11\| −0.05 to −0.4 dB).

**Cause.** The port's mode solver weighs the transverse divergence at
each node, ε⁻¹ D'·(εE), to keep its modes free of charge, and left out
an axis's term at a node short of one of its cells: at a magnetic end it
took normal E to mirror evenly, so the difference vanished. Normal E
mirrors oddly there, and vanishes on the wall. Without the term, normal
E could end on the wall as on a conductor, and the solver found the mode
of an electric wall: E across it, none along it. The FDTD's grid held a
magnetic wall, so the launched mode did not fit it and reflected.

**Fix.** At a magnetic end the node keeps its one cell's term: over the
node's half dual cell, E/(Δ/2) is the mirror's (E − (−E))/Δ. Electric
ends hold their g at 0 as before. Guarded by
`a_port_beside_a_magnetic_wall_carries_the_half_lines_mode`: a square
coaxial line's half with a magnetic wall through its axis reads twice
the whole line's Z within 0.03 % (1 % off, with 1.6 % reflected,
before). c14's even mode now extrapolates to 66.205 Ω against Cohn's
66.168 Ω. A parallel-plate line between magnetic walls, reported to
diverge at 0.04 ns, runs clean before and after this fix (\|S11\| 10⁻⁵
at 600 and 1200 cells per wavelength): it does not reproduce.

## Degenerate TEM modes in a closed box that a polarization could not part

**Symptom.** Two strips in one shielded box (`c14`) carry two TEM modes
of one index. A port listing `tem` at 0° and at 90° got one and the same
mode for both terminals: its S-matrix sent all of the first terminal's
power to both of the other port's terminals.

**Cause.** A `tem` mode takes the combination of the degenerate set whose
mean E points most along its angle. In a closed box E = −∇φ with φ
constant on each conductor's closed outline and on the shield, so every
TEM mode's mean E is 0, and the pick fell back to mode 1 whatever the
angle.

**Fix.** Where the set has no mean E, a `tem` mode takes the combination
its voltage path sees most, out of what the port's earlier modes leave,
so a path from each conductor to the shield gives each its own mode, as
CST's multipin ports do; a `tem` mode without a path is refused there,
with the advice to add one or list eigenmodes. Guarded by
`tem_modes_in_a_closed_box_are_picked_by_their_voltage_paths`.

## An energy-decay stop that cut a plane wave's scattering short

**Symptom.** The validation's Mie spheres (`c32`) at the default −40 dB
read the PEC sphere's backscatter −0.36 dB low at ka 0.5 and −0.064 dB at
ka 1 at 30 cells per wavelength, and worse with a larger air box (+1.07
and −0.37 dB); the errors grew as the cells shrank. At −60 dB they were
−0.068 and +0.005 dB.

**Cause.** The energy-decay stop measured the energy in the domain
against its peak, and with a plane wave the peak is the incident
pulse's, which crosses the total-field region whatever the structure
scatters. A weak scatterer keeps a small share of it, so its ringing was
cut once the pulse had left: the stop measured the pulse, not the
scattering. The larger box held the pulse longer, which raised the peak
against what was left.

**Fix.** A run with a plane wave (1D, 2D, 3D, Bloch too) waits for the
wave to cross the domain, a transit after its drive ends, and measures
the decay against the energy left then: the scattered field's. What
scatters less than −20 dB of the peak is measured against that, so an
empty or nearly empty domain stops at most 20 dB further down than its
level; tying that floor to the level instead let a −60 dB run go to
−120 dB, where single and double precision crossed it hundreds of steps
apart. Ports and sources keep the peak, as CST does: their drive is the
problem's own energy. The default stays −40 dB: c32 at −40 dB now stops
where it stopped at −60 dB before (2.42 against 2.04 ns for the PEC
sphere, 6.25 against 4.06 ns for εr 4), with the same results to the
bit. Guarded by `a_plane_waves_decay_is_measured_once_it_has_passed`;
`bloch_periodic_runs_on_the_gpu_as_on_the_cpu` now lets the two stop a
check or two apart.


## Conformal walls that converged at first order

**Symptom.** Conformal PEC walls converged at first order where Dey and
Mittra's scheme is second order: the validation's turned box (`c02`)
was 29.6 times further off than the straight one at the same cells, and
a circular guide's TE11 from the port's mode solver was off by −0.87,
−0.37, −0.25 % at 15, 30 and 60 cells per wavelength.

**Cause.** A face too small for its edges counted as larger, its area
raised until its row of the update fit the time step. That touched most
cut faces, not only slivers, as a face a curved wall crosses keeps more
of its edges than of its area, and moved the wall by an amount that
shrank only as the cells did.

**Fix.** Such a face borrows area from its neighbors in its plane (the
enlarged-cell technique), and the lenders' E edges take the transpose
of the borrowed terms, so the update keeps its energy and the global
step. Strips along a conductor keep their caps instead, which a guide's
modes do not feel. Four pitfalls on the way, each a growing field:

- Merging a lender's terms per E edge by its index alone joined H_y's
  and H_z's at the same index; the merge goes by component and index.
- A lender's E edge that a later stage holds at 0 (an edge inside a
  conductor the walls count open) still took the borrowed terms, with
  the medium it had when the walls were built. The terms now step with
  the E's medium as the run has it, on the CPU and the GPU.
- Lenders' E edges on the PML's face must take their terms too (without
  them the fields diverged within 2 ns), but faces lying in that face
  must not borrow: their E step in the PML, and a coax running into it
  grew 1.2 times over a run's second half. They count as larger, as
  before, and the port's check compares an H along its normal there as
  it does in the PML.
- A strip that borrowed across a guide's run mixed its H with its
  neighbors' across it, which a TEM mode carries: a coax reflected 0.7 %
  and its V/I was 1.5 % off.

The power iteration of the step's operator (random fields, stepped and
renormalized, its peak's place printed) found each growing mode's place
in one run. Guarded by `conformal_walls_converge_at_second_order`: TE11
off by −0.251, −0.069, −0.017 %, order 2.03.

## A slanted thin wire whose current left charge on the grid

**Symptom.** A free straight wire under a plane wave rang where its
length said along an axis, and half a cell off the mesh lines too, but
0.9 % high tilted by 30° (and 60°) and 1.2 % low at 45°, with a mode at
6 GHz that hardly decayed. Its radius' effective R0 changed by 0.04 in
ln between the tilts, where 0.5 moved the resonance by 1 %.

**Cause.** The wire's current was spread over the E edges with
quadratic B-splines integrated along its path, and its voltage read
with the same weights. Along an axis the spread current is free of
divergence on the grid; slanted, the x and z components' splines sit on
lattices staggered apart, so a uniform current left a pattern of charge
along the wire that the wire did not have, which changed its
capacitance by the angle.

**Fix.** The current is deposited so that the grid's charge is the
wire's (Esirkepov, 2001): moving a unit charge along the path in steps
of at most half a cell, each node's charge, spread by the same splines,
changes by what its edges carry. The voltage is read on the same edges,
so the update still keeps its energy. The wire's own ring-down then has
one frequency at every angle, and the backscatter peaks within 0.3 % of
the wire along z.

A second one at the same place: the splines of a wire standing on an
electric face reach past it, and their weights there were dropped, so
the face held a share of the foot's charge and lost the image's current:
the monopole rang 4.6 % above its dipole. They now land on their images
inside (charge and a current along the face change sign, a current
across it keeps it), and the monopole rings with its dipole within
0.01 %. Guarded by
`straight_wires_scatter_as_a_moment_method_says_at_any_angle`.

## A polygon strip whose sides inside its bounds got no mesh line

**Symptom.** c50's Wilkinson, its bends mitered, drawn as one polygon
sheet per bend instead of overlapping boxes, moved its center from
4.78 GHz to 6.29, 6.18 and 6.03 GHz over three levels, still falling.
Its 50 Ω outputs' inner sides, at y = 3.21 and 6.79 mm, had no mesh
line.

**Cause.** The mesher put lines through each object's bounding box
only. A box strip is its own bounding box; a polygon bend's sides
inside its bounds fell between lines, so its widths, and with them its
impedances, were staircased by up to half a cell.

**Fix.** An untapered extrusion of a polygon, a sheet's too, gives a
line along each of its straight sides that runs along an axis. The
mitered Wilkinson's center then converged (5.80, 5.78, 5.73 GHz).
Guarded by `a_polygons_sides_along_the_axes_lie_on_mesh_lines`.

## Microstrip port regions that cut into the line's mode

**Symptom.** c50's ports warned that 1–2 % of the mode's power lay in
the outer tenth of their planes. Their regions reached ±4 mm around
each line, about 3.3 strip widths, and up to h + 5 mm under air to
h + 8 mm.

**Cause.** A region's edges inside the domain are walls of the port's
own, which the line's fringing field still reaches; the mode the port
launches and reads is the line's in a box that narrow.

**Fix.** The Wilkinson's regions reach ±7 mm, the most its outputs
16 mm apart allow, and every region reaches the air's top. The
Wilkinson's isolation moved by 1.4 dB at the finest level and the
branch-line's split from 0.48 to 0.51 dB: a port region is part of the
model. The branch-line's ports, a quarter wave apart on each face, can
reach ±5.2 mm only. The warning then stayed at the finer levels on
both, which was the warning's own fault (below); measured by width, no
c50 port warns.

## Sheets the GUI drew without their bevels, arcs and holes

**Symptom.** A sheet's mitered bends, fillets, arcs and holes were in the
model and the solver meshed them, but the GUI drew the sheet with square
corners and no holes; a sheet profiled as a path, circle, ellipse or ring
was not drawn at all.

**Cause.** The GUI drew sheets with their own outline code, which took a
box's or a polygon's bare points and nothing else, while objects went
through the shared outline code that cuts bevels and turns arcs.

**Fix.** A sheet's profile is moved into x and z the way the solver
reads it (its plane's axes become x and z, bevels' edges renamed so) and
drawn by the same outline code as objects, as faces with their holes. A
hole turns against its outline, so a nonzero fill leaves it open in the
field views. Guarded by `conductors.test.ts`.

## A port warning that counted its plane's outer tenth by nodes

**Symptom.** c50's microstrip ports, their regions ±7 mm around a
2.4 mm strip, warned of up to 3 % of their power by their walls at
0.2 mm strips, none at 0.4 mm: the finer the mesh, the worse the
warning, though the region was the same.

**Cause.** The share was summed over the outer tenth of the plane's
nodes. A grid graded fine around the strip crowds the nodes there, so
a tenth of them reached from the wall to within 2 mm of the strip.

**Fix.** The outer tenth is of the plane's width: each field point's
distance from the plane's edge, by the cells' lengths. Guarded by
`a_port_warns_of_power_by_its_walls_by_their_distance_not_by_its_nodes`:
an air microstrip with its strip meshed at 0.1 mm warns with ±2 mm of
region, not with ±8 mm.

## A study record lost to a write of its own

**Symptom.** Closing a study failed now and then with "No such file or
directory", though the study and its directory were there; one test in
six failed, and more often once queued jobs were arranged on every
change.

**Cause.** Every JSON file of a job was written through one temporary
file, `study.json.tmp` beside `study.json`, then renamed over it. When
the study's own thread and a request wrote its record at once, both wrote
the same temporary file, and the first rename took it away from the
second.

**Fix.** Each write has a temporary file of its own, named with a random
id, so writers at once each replace the file whole and the last one
stays. Guarded by `a_study_verifies_its_best_points_and_corrects_the_others`.

## A wire half straight, half along the axes, that resonated by its order

**Symptom.** A 150 mm dipole whose upper arm was a wire along the axes
from the feed to 190 mm and a straight wire on to its end resonated at
0.9691 of c/2L; the other way round, 0.9283; at 40 cells per wavelength.
Its arm all straight gives 0.9549, all along the axes 0.9469, so either
joined arm lay outside the two, each its own way, at 170, 190 and 210 mm
alike.

**Cause.** Not the joint: an arm split within one model resonates as
the whole (0.9550, 0.9467), and the two orders' mean, 0.9487, lies
where the arm's halves put it; a fault at the joint would move both
orders alike. The straight wire's L' and C' come from the lattice's
Green function over its splines, the wire along the axes' from its first
ring of cells: they differ a little per length, and an arm half of each
is a stepped line, whose resonance moves with the step's side, as a
stepped-impedance resonator's does. At 80 cells per wavelength the swing
is ±1.4 %, against ±2.2 % at 40.

**Fix.** None in the joint. Draw a resonant stretch of one kind; join
the kinds where the current is small or the stretch is not resonant.
Guarded by `straight_wires_join_wires_along_the_axes`, which judges the
orders' mean.

## A free wire end that was stiffer than the time step

**Symptom.** A free 150 mm wire along z, radius 0.5 mm, in an open box
under a plane wave along y, diverged at 8.49 ns at 40 cells per
wavelength, on its way to −60 dB; the same wire straight ran out. Fed
by a port, wires along the axes had run out.

**Cause.** A free end's node sits mid-way in its dual cell, so its E
edges across the wire took half their weighted ε, ε w/2, after the faces
had taken their μ/w from the edges' whole weight w. Edge and faces then
held εμ/2: a cell √2 faster than free space, against a time step set by
free space (and by √w past w = 1). Not the plane wave: without the
halving, or with the time step 1/√1.2 shorter, the run is stable. A
port's resistance had damped the end's mode; a free wire under a plane
wave has only its radiation.

**Fix.** The halving is the edges' weight, w/2, before the faces take
theirs, so the faces around them take w/2 too, as for any weight: no
face is stiffer than free space. The resonance barely moves: 0.9199 GHz
in backscatter, against 0.9202 GHz with the old ends at the shorter
step. Guarded by `a_free_wire_along_the_axes_holds_under_a_plane_wave`,
which diverged before.


## Extrusion anchors that read every profile in x and z

**Symptom.** An extrude over a sheet across z, its box profile from
(0, 0) to (4, 3) in x and y, named its `end` cap center at y = 0, not
1.5, and its corners along x alone.

**Cause.** The anchor features took an extrusion's profile corners and
center from the profile's x and z, as for an extrusion along y, the only
kind an object had been drawn with. A profile in x and y read its y as
absent, 0.

**Fix.** Corners and centers are read in the profile's own plane axes,
those across the extrusion's axis. Guarded by
`extrudes_and_revolves_sweep_their_sheet_into_a_solid`.

## A stretch turned back into a point kept its formulas

**Symptom.** Unticking *Stretch in $u* on a point failed with
"path[1].x may not use $u".

**Cause.** The form put the point back where its fields' values said, but
a stretch's coordinates are formulas in `$u`, whose values come back as
varying, not as numbers. With no number to take, the form kept the
formulas on a plain point, which the editor refuses.

**Fix.** The forms read a stretch's start from the sampled shape or path
the editor sends to draw (`entryStarts` in `stretches.ts`): an entry's
first sample is where it starts, whatever `from` says.

## A new node field that undo forgot

**Symptom.** Undoing a change of a node's placement in the GUI did
nothing.

**Cause.** The GUI's undo sets a node back with a patch built from its
info (`nodeFields` in `edits.ts`), which lists the fields one by one.
`place` and `top_level` were new and not in the list, so the patch left
them as they were.

**Fix.** Both are in `nodeFields`. A new node field goes there too, or
undo, redo and undoing a delete lose it.

## A version 2.0 reference read as one impedance for every port

**Symptom.** A Touchstone 2.0 file whose ports had different reference
impedances, such as our own export of a 50 Ω and a 75 Ω port, read as a
block whose S was wrong at the second port, with no error.

**Cause.** The reader took the first value of `[Reference]` and used it
for every port. Version 2.0 gives one value per port, and may spread
them over several lines.

**Fix.** The reader takes an impedance per port, over as many lines as
it needs, and renormalizes S to the first port's impedance, through Y,
or through Z when I + S is singular. Guarded by
`ports_of_different_references_are_renormalized_to_the_first` and by
`s_matrices_export_as_touchstone_files`, which reads a 50/75 Ω export
back.

## New node fields that a patch dropped without a word

**Symptom.** Moving a drawn part, or changing a drawn line's shape, by
the API answered 200 and changed nothing; a copper shape's change was
refused as a solid's would be.

**Cause.** `Nodes::update` lists, per field, the kinds that take it, and
builds the new fields as sources only for the kinds it names. The new
kinds' fields were in `NodePatch` and in the patch's `match`, but not in
those lists, so the patch was applied to nothing. A patched `shape` was
checked as an object's, where a path is no 3D shape.

**Fix.** The drawn board's kinds and fields are in both lists, and a
patched shape is checked as a solid's only on an object; copper's is
checked with its kind. A new node field goes in `NodePatch`, the field
table, the source patch and the GUI's `nodeFields`. Guarded by
`a_drawn_board_builds_its_layers_copper_pads_and_vias`, which patches a
part and a line.

## A clearance's round corner that notched a fill at a port

**Symptom.** A grounded CPW drawn with zones, its line ending on the
domain's x faces, was refused by its waveguide ports: "the structure
changes between the x_min face and the port's measuring plane". The
fence's vias were well inside.

**Cause.** Clearances were grown with circles drawn *around* the true
circle, so that what kept clear of the polygon kept clear of the
circle. Where a clearance's corner met a straight edge, as at the line's
flat end on the board's edge, the polygon's corner pointing along the
edge stood 0.6 µm past it. The fill got a notch there, the mesher put a
line through it, and the face's plane differed from the one inside.

**Fix.** Circles and stadium caps have their corners *on* the circle, so
nothing reaches past a line that touches it; the fill then keeps clear
by a hair less than the clearance (0.2 % of it at 48 corners a turn).
`a_grown_square_has_round_corners_outside_it` checks the corners.
The port still refuses a copper sheet that ends exactly on its face,
fill or not: a line ending at the board's edge cannot meet a waveguide
port there yet, and runs use discrete ports or TDR instead.

## An element across a part's pads that the mesh lost

**Symptom.** A drawn matching network with a 0402 capacitor between two
lines, its element from pad `C1.1` to `C1.2`, was refused by the 3D
solver: "element 'C1' has its device on an edge a conductor's wall
cuts" on the drawn board, and "element 'C1' ends off the mesh lines" on
the same board exported to KiCad and imported back.

**Cause.** The lines were typed to end 0.11 mm short of the pads'
centers, under the pads. Mesh breakpoints closer together than the
smallest cell are merged, the first one kept, so a line end could take
the place of the element's end; then the element had no mesh line to
end on, or its middle edge, where the device goes, fell on a pad.

**Fix.** Element, port and monitor path ends are now required
breakpoints, in 2D and 3D: a geometry breakpoint closer to one than the
smallest cell gives way to it, before it or after
(`a_required_breakpoint_wins_over_a_close_one`). The imported board,
whose pads and lines are separate pieces, still met it after the drawn
one's traces were ended on the pads, anchored, as the layout view
writes them.

## A fill with holes that imported but could not run

**Symptom.** A drawn board exported to KiCad and imported back built a
valid model, but its setup was refused: "sheet 'board/F.Cu/GND/pad
B1.GND 4': the polygon's edges 34–35 and 106–107 cross".

**Cause.** A polygon with holes goes to KiCad as one ring with a cut
from its outline into each hole and back along the same edge, as KiCad
writes its own zone fills. The import kept that ring as a plain
polygon, and the shape check, which refuses edges that touch as well as
cross, found the cut's two ends meeting at one vertex. Any KiCad board
whose fills have holes was caught by it.

**Fix.** The import splits a ring at each edge followed later by its
exact reverse, and keeps the largest loop as the outline and the rest
as holes. `a_fractured_zone_fill_imports_with_its_hole` checks it.

## A quick second edit that undid the first

**Symptom.** On a part's form, typing a net into pad 1, pressing Tab and
typing one into pad 2 kept only pad 2's: pad 1 went back to its old net.

**Cause.** A part's footprint is sent whole, built from the part as the
form last received it. The second edit went out before the first one's
change came back, so it was built from the old pads and put pad 1's old
net back.

**Fix.** The form keeps each footprint it sends until the project's
revision moves past it with nothing in flight, and builds the next edit
on it; a change to one pad or one coordinate merges into that footprint
rather than into the part's. Any form that sends a whole value made from
several fields needs the same care.

## A trace anchored to a pad that ended across the board

**Symptom.** A drawn matching network run on the GPU gave |S11| = 1 and
S21 near −35 dB, as if its 1 pF series capacitor were open, on the
drawn board and on the same board exported to KiCad and imported back.

**Cause.** The feed's last point was typed as the pad's coordinates,
(14.49, 8), and its `end` anchored on pad `C1.1` at the same place. An
anchored point's x and y are an offset from the anchor, so the feed
ended at (28.98, 16); the line after the capacitor, anchored the same
way, started off the board. Port 2 met only a stub. The export carried
the same copper to KiCad, so both runs agreed and the comparison alone
could not show it.

**Fix.** Write `0`, `0` for a point that sits on its anchor, as the
layout view does when it snaps an end to a pad. Look at the drawing, or
the board's `start` and `end` anchors, before trusting a run.

## An imported board that ran eleven times longer than the drawn one

**Symptom.** A drawn board and the same board exported to KiCad and
imported back gave similar S, but the imported one meshed to 4.5
million cells down to 10 µm, against 1.7 million, and its run took
1 h 54 min against 10 min.

**Cause.** The export writes each custom pad with a 0.01 mm circle as
its anchor, inside its primitives. The import made the anchor a copper
piece of its own, and the mesh asks for cells near a flat conductor as
fine as its narrowest width: five specks, five bands of 10 µm cells
across the whole grid.

**Fix.** A custom pad's anchor whose corners all lie in one of its
primitives is left out on import: KiCad draws the pad as their union, so
it adds nothing
(`a_custom_pads_anchor_inside_its_primitives_is_no_piece_of_its_own`).
The two boards now mesh within 3 % of each other's cells, with the same
time step.

## Browser tests that passed without the fix they guard

**Symptom.** A Playwright test of "hiding a board's parts hides their
elements" passed against the code without that fix.

**Cause.** It checked that no selected row named R1 showed in the tree
after a click on the hidden part. Without the fix the click did select
the element, but the tree kept its row folded away, as the other bug of
the same report did, so nothing selected showed either way.

**Fix.** The test unfolds the parts first and checks the element's own
row. A test of a fixed bug is run once against the code without the fix,
on a scratch copy, to see it fail. Two more traps met writing them: a
view cube face is turned in 3D, so a pointer click at its box can land on
a neighbor face (the tests press the button itself); and `getByRole`
names match by substring unless `exact` (a corner "View from top front
left" for "View from top", a tab's "Close … undo" for "Undo").


## A periodic cell whose ports took two minutes to set up

**Symptom.** The 3D tests had grown to over nine minutes. A periodic
cell with two ports stepped in seconds but spent 117 s before its first
step.

**Cause.** The ports' mode solver retries in a Krylov space twice the
size until every pair's relative residual is under 1e-9. On these cross
sections (some 1,700 unknowns) rounding holds the residual at 1.0–1.3e-9,
so most solves used all five attempts, up to a space of 768, each
doubling some five times the cost of the last. The suite had a second
cost: every test's run took half the machine's threads while some 30
tests ran at once, so their workers outnumbered the cores many times and
spun waiting on each other.

**Fix.** A solve also stops when a doubling no longer cuts the residual
tenfold and the residual is under 1e-7. Test runs take two threads, and
the slowest tests stop where their checks stop changing. The suite went
from 552 s to 343 s, and a run's per-test times are worth reading as a
step count against its setup time before trimming steps.


## Views that blanked on every edit of a board

**Symptom.** With a drawn board, every edit blanked the layout view
("Drawing the board…") for a moment, the 3D view said a solid had a
field without a value, and the tree showed the board as having no
material.

**Cause.** The GUI keys a board's view by everything in the board, so
an edit asks the editor for a new one, and until it came the views had
no board at all. A board has no material of its own either, yet its row
in the tree printed one.

**Fix.** While a board's new view loads, the views draw its last one;
the 3D view says "Drawing the board…" only for a board never drawn, and
a board's row names no material.


## Undo that left a project unsaved

**Symptom.** Undoing every edit since the last save still showed the
project as unsaved.

**Cause.** A project reads as unsaved when its fingerprint, a hash of
the project as saved, differs from the one taken at the save. Undo
sends the inverse edits, which give back the same content but not the
same ids: a field added and cleared again, or a node created and
deleted, left the expressions it took under new ids and the id
counters moved on.

**Fix.** The expression engine hands out the lowest free expression and
parameter id and saves its counters as one past the highest id in use,
so an edit undone gives its ids back. The fingerprint leaves out the
node, material and signal counters, which never go back since clients
hold on to those ids.

## A ground pour around a via fence that meshed for 19 seconds

**Symptom.** A small drawn board with a microstrip, a via fence beside
it and an F.Cu ground pour meshed for 19 s to only 553k cells. Without
the pour it took 3.7 s.

**Cause.** The pour's fill is one contour whose holes are the clearances
cut around every fence via, some 600 straight and arc pieces. The mesh
asks the material of each of its samples, and the contour's point test
read every piece for each one: the distance to it (an `atan2` and a
`hypot` for an arc), its crossings of the ray, and, before even that,
the contour's size for the tolerance, summed again over all pieces.

**Fix.** A contour's loops keep an index, built on the first point test:
the pieces in rows across z, each with its box. A test reads only its
row, and skips a piece wholly left of the point or off its z. A loop
wholly right of the point is skipped too: the ray crosses it once each
time the loop's points pass the point's z, so it flips the answer only
by the ends of its pieces that no other end matches bit for bit, which a
closed loop has none of, and those few are kept. The answers stay those
of reading every piece, so the mesh came out the same, cell for cell, in
5.9 s; a fence along the ray's own row tests 240 times faster
(`a_pour_cut_around_a_via_fence_is_tested_quickly_and_alike`).

## Boards with many objects that meshed slowly

**Symptom.** An imported KiCad board, a few dozen pads, traces and vias,
took 10 s to mesh; a drawn board 3.6 s.

**Cause.** The 3D mesher asks the material at every subpixel sample and
edge point, and each question read every object's box to find those
that hold the point: 140–170 million questions, each through every
object. The walls then took each cut face's open area twice, once for
the caps and once more when the second plan rebuilt them, one after the
other.

**Fix.** From 16 objects up, the materials keep bins of the domain, each
listing the objects whose boxes reach it, built once on the first
question; a question reads only its bin, in the objects' order, so the
answer is the one the full scan gives. The walls take each cut's area
once, in parallel, before the caps. The meshes came out the same, byte
for byte, 3.7–4.8 times faster: the KiCad board in 2.2 s, the drawn one
in 1 s.

## A mesh made again on every show

**Symptom.** Hiding the mesh and showing it again, with nothing changed,
meshed the model again.

**Cause.** The view asked the job service for a mesh each time it was
shown; the answer was kept only while shown.

**Fix.** The GUI keeps the last four meshes by the job spec they came
from and the service that made them, so the same spec takes the mesh
made before; a failed one is forgotten.

## Copper on the mesh plane hidden from above

**Symptom.** With the mesh plane on a board's top face, the top copper
showed from below but not from above.

**Cause.** The layer of cells beside the plane was drawn over
everything, ignoring depth, so faint specks of faces cut by float error
would not show through it. From above, the kept cells are the board's,
and they covered the copper lying on the plane; from below they are
air, left clear.

**Fix.** The cells are drawn depth-tested and pushed behind faces lying
on the plane, which stay whole as the cut keeps a little slack. While
the cut is on, solids show their insides, so one the cut opens shows in
its own color, as a cap would.

## A magnetic wall that doubled the curl at its face

**Symptom.** A field that varied across a magnetic wall grew without
bound: half a periodic cell between magnetic walls on its planes of
symmetry, with a block cut by one of them, reached 10⁶ within 2 ns. The
existing tests never saw it: their fields did not vary across the wall.

**Cause.** The 3D solver gives the E on a domain face half a cell's
dual length, and on a magnetic wall it also set the ghost H beyond the
face to the negative of the H inside, as an image. Both stand for the
half cell outside, so together they counted it twice: the face's E
took 4H/h where image theory gives 2H/h.

**Fix.** The ghost stays 0 on magnetic walls, on the CPU and the GPU;
the half dual length alone gives 2H/h. The half cell now steps as the
whole period does, to rounding on the CPU and to 5·10⁻⁷ on the GPU
(`a_magnetic_wall_on_a_plane_of_symmetry_leaves_the_fields_as_they_were`).
The 2D solver already left its ghosts at 0.

## A thin wire that read thicker than its radius

Run as a thin wire, a metal post 0.3 mm in radius across WR-90 reflected
|S11| 0.861 at 8 GHz, where Marcuvitz's shunt reactance and the meshed
post both give 0.824: it read as a post of 0.40 mm. Thinner wires read
worse, 1.8 times their radius at 0.1 mm and 2.5 times at 0.03 mm. The
axis wire's weight, w = 2/ln(Δ/r), takes a bare line of held edges as a
wire of e⁻²Δ = 0.135 Δ; the square lattice's own is 0.1985 Δ (its
Green's function far out, as straight wires already took it), and the
first ring of four faces holds a quarter of μ in its inductance, not
the coax's 1/2π. A wave along a wire keeps its speed either way, since ε
and μ scale together, so dipoles resonated where the moment method has
them and hid it; a post across a guide reads the inductance alone.

**Fix.** 1/w = 1 + (2/π) ln(0.1985 Δ/r): one at the bare line's radius,
and the coax's ln(R0/r) added to the ring. The post reads within 0.002
of Marcuvitz's at 0.3 mm and 0.003 at 0.1 mm (30 cells per wavelength).
Baba, Nagaoka and Ametani (IEEE Trans. EMC, 2005) measure the bare
line's near field as a wire of 0.23 Δ and scale σ with ε, as the ring
does, so a via in a lossy substrate needs nothing more. Railton's own
weight for cells that are not square, 2 atan(Δ⊥/Δ)(Δ/Δ⊥)/ln(Δ/r), read
the post twice as far off (0.005); a cylinder whose cells across it are
more than 3:1, where Taniguchi et al. (2008) find that weight drifting,
is meshed as a solid instead. Guarded by
`a_thin_wire_post_reflects_as_its_radius_says` and
`a_thin_post_runs_as_a_wire_and_scatters_as_the_meshed_post`.

## Mirrored meshes that moved tests' answers

**Symptom.** Meshing symmetric models with lines that mirror failed
eight 3D tests: discrete ports across strip lines off by 3 %, a sphere's
pole field 2.57 instead of 3, the conformal walls' order 1.66 instead of
2, a tilted guide's phase and a smallest cell just past their limits.

**Cause.** Three things. A mirror forced a line in the middle of paths
that cross it, so a strip line's port lost its device edge's place; a
path crossing the middle now keeps the axis as it was. The sphere's pole
landed on a node on its surface, which counts as outside but averages an
edge in the metal; the test now takes the nearest node off the surface
and compares it with the static field there, E₀(1 + 2a³/r³). The rest
hung on one mesh: the conformal order is measured over a fourfold range
rather than one doubling, the tilted guide's phase moves between 0.13
and 0.18 with the count of cells across it, and the middle span's even
count can put a cell under the relative minimum.

**Fix.** The mesher skips axes crossed by a path, and the tests measure
what they mean (`a_rectangular_guide_at_30_degrees_passes_te10_between_ports_along_it`,
`monitors_hold_no_field_in_a_perfect_conductor_and_the_surface_field_outside`,
`conformal_walls_converge_at_second_order`,
`global_mesh_settings_coarsen_the_padding_and_refine_metal_edges`).

## A box test whose fully fine reference moved with its lines

**Symptom.** A small PEC sphere beside a fed dipole, put in a box, came
out at the dipole's S11 without the sphere: off the fully fine run by
0.0275, while the sphere seemed to move S11 by 0.0353.

**Cause.** The fully fine mesh runs the sphere's lines through the whole
domain, and near the dipole's end they changed the dipole's own cells.
An invisible sphere (ε 1.0001, same lines) moved S11 by 0.0357; the
sphere itself only by 0.0013. The box, which keeps the dipole's cells,
was right; the reference was not.

**Fix.** The test puts the sphere beside the feed, where its effect
(PEC against the invisible sphere) is 0.0279, and checks the boxed run
against the fully fine one within a third of it
(`a_small_sphere_beside_the_dipole_goes_to_a_box_and_scatters_as_fully_fine`).
Compare refinement against a reference whose extra lines alone do not
move the answer, or measure what the lines alone do.

## A box inside a box too close to its parent's conductor

**Symptom.** A 1.5 mm sphere above an 8 mm one, both by a dipole, gave
`no boxes: … the fine box's surface cuts a conductor's wall …`, and
every box was dropped: the model fell back to the fully fine mesh.

**Cause.** The small sphere's box, inside the big sphere's box, came
1.2 mm from the big sphere. In the big box's grid the sphere's walls
changed the points next to the small box's surface, which the coupling
must own. A rule that keeps boxes one parent cell off other conductors
dropped the big sphere's box too: the cell there is about 4 mm, the
dipole's arm 3 mm from its face, though that box coupled well.

**Fix.** A box that cannot be coupled leaves its features on its parent,
and the model is meshed and planned again without boxing them; the run
notes `left on its parent grid: the box over …: why`. Only a model grid
that cannot be built with boxes falls back to the fully fine mesh. Let
the coupling decide what it can couple instead of guessing a distance
that suits one level.

## A subgridded far field whose phase moved with the box

**Symptom.** On the Mie sphere project, the subgridded far field matched
the fully fine one in magnitude within 1.3 %, its RCS within 1 %, but
its E was turned by a phase that grew with frequency: 0.26 rad at
ka = 0.5, 1.6 rad at ka = 3, the same in every direction.

**Cause.** A plane wave's signal is its value where it reaches the
extent's nearest corner, read from the grid the solver steps. With
subgridding that grid is the fine box, so the wave was timed from the
box's corner and arrived late by the distance between the corners.

**Fix.** The corners are the coarse grid's, which spans the domain. The
sphere test compares the backscattered E's phase with the fully fine
run's (0.005 rad apart; −2.4 rad before). Wherever the solver reads the
extent, with a fine box it means the coarse grid's lines, not the
stepped space's.

## Mirrored ports that did not find each other

**Symptom.** Two dipoles mirrored through x = 20 mm over a lossy slab
ran alone instead of as mirror parts: first no plane at x or y was
found ("its materials do not"), then no plane at x near the ports, then
the planes were found but the ports were not grouped, and once grouped
their S-matrix differed from the ports' whole runs by 2·10⁻³.

**Cause.** Four things. The check compared which material a point on a
face belongs to, which breaks ties by direction, so the slab's face
and its image disagreed while their coefficients matched. The test's
second port ran back against the first, and a port's device edge sits
at its start, so the reversed port was not the first's image: the
model really was not symmetric. Finding a port's image used the fold
that maps only points above the plane to below, so a port below had no
image. And the whole runs to compare with were run with `symmetry:
off`, which also meshes without mirrored lines: a different grid.

**Fix.** Detection checks the update's coefficients only, the test
runs both ports the same way, a port's image is reflected from either
side, and the test compares the parts with the ports' runs alone on
the same mirrored grid (a test switch turns the grouping off;
`two_mirrored_ports_share_their_mirror_parts`).

## Timings on a shared machine

The first timings of half runs said a quarter's update cost some 70 %
of a half's, and blamed the rows cut by the plane through x. The build
machine was running other jobs at a load of 35 on 32 threads; on the
idle machine the same quarter's update took 31 % of the whole run's.
What did not scale was the recording: a whole-box monitor read every
point through the fold. Check the load (`uptime`) before and after
timing, and time the pieces (update, recording) rather than the loop.

## A whole run on another mesh

The first test of waveguide ports in quarter runs compared them against
a run with symmetry off and found S off by 10⁻²: wrong walls, it
seemed, or a port read that did not fold. The monitors gave it away,
with 4368 nodes in one and 5103 in the other: symmetry off also meshes
without the mirrored lines, so the two runs stood on different grids.
A test of a half run compares it against the whole grid of the same
mesh (`tests::WHOLE`), where it agrees to 10⁻¹³.

## Thin cylinders that shared an id

**Symptom.** None seen in a run; found reading the code while checking
why no board via ran as a thin wire.

**Cause.** A thinned cylinder's wire was found again, when the mesh
sent it back to a solid, by its node's id. A board's holes and a via
fence's vias are separate objects with one node's id, so taking one
back removed every wire of that id, while the other cylinders stayed
out of the objects: they would have vanished from the model.

**Fix.** The wire is the cylinder's by its id and its points. Anything
that finds a model object or wire again by id must allow several with
the same id.


## A tight port region that looked like a subgrid error

**Symptom.** A microstrip ported through a subgridded box gave S 0.08
apart from the full mesh, worst at the lowest frequency; the subgridded
line matched better than the full mesh did (reflecting 0.020 at 2 GHz,
against the full mesh's 0.084, on a plain straight line).

**Cause.** The ports' regions, 8 mm either side of a strip 1 mm up and
6 mm high, cut the line's field: their walls make a mode the open line
does not carry, so both meshes reflected. The box's sides, two coarse
cells past the regions, changed the field near those walls, so the
reflection changed with them. Neither the domain's size nor the PML
was it: a domain twice as large moved the full mesh's reflection by
0.005, and a margin of 8 cells, whose sides lay where the full mesh's
cells are coarse already, reproduced the full mesh exactly.

**Fix.** The test draws the regions 20 mm either side and 20 mm high:
both meshes then reflect 0.003 and agree within 0.001. Before blaming a
coupling, check what the reference itself gets wrong: here a straight
line's S11 would have shown it at once.
