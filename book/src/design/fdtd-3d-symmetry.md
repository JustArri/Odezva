# Mirror planes in the 3D FDTD

A structure that mirrors through the middle of an axis has fields that
split into an even and an odd part there. A run whose field is one part
alone, as when every drive lies on the plane, needs only the half below
the plane: each plane halves the work, two planes quarter it. The
decisions (detect on the mesh, even and odd parts for any excitation,
results whole) are in [2D FDTD](fdtd-2d.md#symmetries-later); this page
is how the 3D solver does it and what is still to come.

## The mesh

Detection needs a grid that mirrors, which a mesher does not give by
chance. Where both faces of an axis are alike and not periodic, its
materials sampled at points of the model's box match their images, and
no element's or discrete port's path crosses the middle, the mesher
meshes the axis as usual but with the span across the middle in an even
count of cells, so that a node lies on it, and mirrors the upper half's
lines onto the lower half (`grid::mirrored_mesh_lines`). The lines
mirror exactly; an axis whose breakpoints or targets do not mirror
(`grid::mirrored`) is meshed as before. `symmetry: off` turns it off.

An even count costs at most one cell across the middle span. It moves a
test's answer only where the answer hung on one mesh: see the pitfall
[Mirrored meshes that moved tests' answers](pitfalls.md#mirrored-meshes-that-moved-tests-answers).

## Detection

`symmetry::planes` checks the built grid, not the model: for each axis
whose lines mirror about a node, every component's coefficients and
materials at each point against its image (to 10⁻⁹), conductors' walls
(open fractions, factors, terms and borrowed area, surfaces' materials),
the points of varying, dispersive or nonlinear materials, the lossy
points, thin wires' taps, and elements: each device edge on the plane,
or its image another element's of the same kind between the mirrored
ends. Resistors, inductors and capacitors of equal values and discrete
ports of equal impedance mirror; diodes, sources, blocks and circuits
only on the plane. An axis that fails is noted (`no mirror plane at y =
10 mm: 'R2' has no mirror image of its kind`).

## A half run: images on the whole arrays

The run keeps the whole arrays and steps only the half below the planes.

- **Fold.** A point above a plane reads its image below, with a sign. E
  is a vector: tangential E keeps the part's parity (+1 even, −1 odd),
  normal E takes the other. H is a pseudovector, the other way round.
  For nodes along the axis the image of array index p is 2m − p, for
  cells 2m − 1 − p, m the plane's node. `Fields` folds every read: the
  recording, ports, elements, walls and wires all see the image without
  knowing.
- **Update.** The rows end at the plane: E and H on nodes along the
  axis up to the plane's node, those on cells below it. After H's
  update the first cells above the plane take their images. For the
  even part that is −H, so the E on the plane meets the curl a magnetic
  wall gives; tangential E on the plane keeps its whole dual length,
  since the grid around it is whole.
- **Everything else steps where it is.** Walls, general points, elements
  and wires above the plane still step, and since they read images,
  they step as their partners below do: their books (a capacitor's
  charge, a wire's current, a wall's loss) are their partners' mirrored,
  and the recording reads them as it would in a whole run. What they
  write above the plane is never read.
- **Energy.** Each point counts its images: twice below a plane, once
  on it, never above.
- **Sample points.** A monitor's or probe's point whose interpolation,
  folded through the planes, reads the same values as another point's
  with one sign per component, and the same materials, is not
  interpolated: it is that point's value with those signs, so a monitor
  across a plane costs its share. Each tap's images are found at its
  first sample, per parity; runs with incident waves interpolate every
  point.
- **Folded once.** A fold costs two integer divisions per plane, so
  what is read at every step from a fixed list is folded once: H's
  first cells above a plane take their sources from each axis' images
  in turn, and the energy balance's face and loss terms keep their
  folded indices per parity. Only reads that move (elements, walls,
  points interpolated afresh) fold as they go.

On a GPU the same holds, with three additions, since the kernels read
the arrays directly rather than through a fold:

- the shader's grid ends at the planes, and the dispatch with it;
- the copies that fill H's first cells above a plane carry a sign bit in
  the source's index;
- every value above a plane that a wall, general point, sheet or wire
  reads or writes is copied from its image right after H's or E's
  update, before those kernels run, so they step as their partners do;
  and the recording's reads above a plane are gathered at their images.

Nonlinear E points read the other components around them, which are not
copied, so a GPU run with them steps the whole grid.

## Which runs

A run steps below each plane that every drive mirrors through, in the
part the drive's own field has:

- **Discrete ports and sources** whose path lies wholly in the plane are
  tangential there, so their field is even. A dipole fed at its center
  steps a quarter of the grid.
- **A waveguide port's mode** whose port the plane cuts mirrors as its
  shape does. Its tangential E on the port's plane, at the mode
  frequency and at every basis frequency, is matched against its image
  through the plane (to 10⁻⁶ of its largest value): mirrored with E's
  signs it is even, a magnetic wall; reversed it is odd, an electric
  wall. A rectangular guide's TE10 is even about its middle across the
  broad wall and odd about the middle of the narrow one; TE20 is odd
  about both. A mode that is neither steps the whole grid: one the mode
  solver mixed from a degenerate pair, one picked at an angle that is
  not along a plane, and every tilted port's. The mode solver is not
  changed: the half run launches the whole face's mode, and what it
  writes above the plane is never read; the port's reads fold like any
  other.

Runs whose drives lie off a plane, or disagree on a plane's parity,
step the whole grid, as do Bloch-periodic runs, runs with ferrites and
plane waves. Each run that steps less notes it (`excitation 'feed'
stepped half the grid or less: it mirrors through x = 20 mm (magnetic
wall), y = 20 mm (magnetic wall)`).

A port reads its whole measuring plane once per step and forms every
basis frequency's overlaps from those values: read once per set of
weights, as before, the folds took more time than the quarter saved. On
a 24 × 8 mm guide with a dielectric block, modes 1 and 2 on both ends
(12–16 GHz, 15 cells per wavelength, 3 ns, four runs), the quarters take
13.8 s against 18.6 s on the CPU, setup and the mode solver included,
with S and the monitors alike to 3·10⁻¹³; on the GPU, where the
quarter's time goes to setup and the per-step reads, both take 13 s
(`a_mode_cut_by_mirror_planes_steps_the_part_its_shape_has`).

On a centered dipole in a 40 × 40 × 60 mm box (15 cells per wavelength
at 10 GHz, 3 ns, the whole box monitored) the quarter run takes 3.7 s
against 10.7 s on the CPU and 1.05 s against 2.46 s on the GPU, with
S₁₁ and the monitor alike to 2·10⁻¹⁵ (CPU) and 5·10⁻⁷ (GPU)
(`a_dipole_on_two_mirror_planes_steps_a_quarter_of_the_grid_alike`).
The quarter's H and E updates take 2.4 s against 8.9 s; before sample
points copied their images, the monitor read every point through the
fold and took 1.4 s of the quarter's 5 s, more than in the whole run.
Setup takes a share no plane halves; larger grids gain more.

## Mirrored ports: runs of parts

A port lying off a plane has a field with no parity there, but the
field splits into an even and an odd part, each of which has one. When
the excitations run include a port and its images through the planes it
lies off (two mirrored feeds, a 2 × 2 array), those runs step together
as the parts instead:

- **The parts.** With `q` planes between the ports, the run has `2^q`
  parts, one per choice of even or odd through each. A part is a half
  run as above, magnetic or electric wall per plane, driving the port
  and every image with `1/2^q` of the source, signed by the part's
  parity through the planes that image is reflected through, and by −1
  where the image port runs back against its mirrored direction.
- **The runs.** A port's own run is the parts' sum; its image through a
  set of planes is the sum with each part signed by its parity through
  those planes. The parts step side by side and each run's recording
  reads its signed sum at every step (`View::mix`): probes, V/I, port
  waves, monitors, far fields, the energy balance's losses, each from
  the mixed field, so quadratic outputs come out right too. Element
  currents are mixed the same way, every image port being driven in
  its part.
- **The energy.** Even and odd parts are orthogonal over the whole
  domain, so the field's energy, the elements' and their books are the
  parts' sums, alike for every run of the group; the energy stop and the
  extrapolation check judge them together.
- **Waveguide ports.** A waveguide mode pairs with its image the same
  way: another listed mode whose launch at the mode frequency is the
  first's mirrored, to 10⁻⁶ of its largest value, with E's signs (the
  mode solver picks each mode's sign, so the image's sign is the
  pair's), and whose β, κ and normalization agree. Every image's mode
  gets a driver of its own on the first run's signal, so each part
  launches all of them, each with its share; the GPU takes the shares
  in its corrections' factors. Planes that cut the port keep the mode's
  own parity in every part. Overlaps are linear in the field, so each
  part's are read once a step, through folded indices kept per parity
  like the balance's, and every run of the group sums them with its
  weights, as it does the balance's reads. The guide above, its two
  ends mirrored through z = 15 mm, steps each mode's pair as two parts
  of an eighth, its S-matrix and monitors alike to the runs alone to
  4·10⁻¹⁵ on the CPU and 3·10⁻⁷ on the GPU
  (`mirrored_waveguide_ports_share_their_mirror_parts`). At 30 cells
  per wavelength, S only, a pair's loop takes 11.9 s against 2 × 7.1 s
  for its runs alone on the CPU, and 9.0 s against 2 × 4.3 s on the
  GPU: the gain the discrete pairs show, short of the twofold the work
  promises. Read per run and through the fold, the overlaps had made
  the pair three times as slow as its runs alone.

Two runs of half the grid take the work of one whole run, so the parts
pay only for groups: a lone port off a plane runs as before. They need
the field linear: models with nonlinear or time-varying materials,
diodes or circuits run the ports alone, as do ports with different
signals, Bloch runs and ferrites. Each part holds a whole grid's arrays,
so a pair takes twice the memory of one run; on a GPU where the parts do
not fit together the runs step alone.

Two dipoles mirrored through x = 20 mm over a lossy slab, both lying on
y = 20 mm, so each part steps a quarter against a half for each port's
run alone: the parts' S-matrix, energy balances and field monitors match
the runs alone on the same grid to 6·10⁻¹⁵ on the CPU and 7·10⁻⁷ on the
GPU (`two_mirrored_ports_share_their_mirror_parts`). With only the
S-matrix recorded, at 15 cells per wavelength, the parts take 30.2 s of
stepping against 34.8 s for the two runs alone on 32 threads, and 1.45 s
against 1.42 s on an RTX 3090; at 25 cells, 80.7 s against 86.3 s and
1.83 s against 2.30 s. The grid's work halves, the time less: these
grids are small, and the GPU's steps are bound by their dispatches.
With the energy balance and monitors recorded too, the parts took as
long as the runs alone (18.0 s against 17.7 s at 12 cells per
wavelength). Two things ate their gain: filling H's first cells above
each plane folded every point, two planes per part, and the balance's
10,672 face terms and lossy points were folded at every read, twice
the reads of a whole run. With both folded once, the stepping loops
take 14.4 s for the parts against 7.8 s for each run alone and 13.2 s
for a whole run. The balance's reads run on the pool, which halves
them; a step's reads take about as long as the pool's threads take to
wake, so more threads gain nothing.

## Still to come

- **Half the mode solver.** A port on a symmetry plane could solve only
  half its mode, with its power and impedance by wall type, as
  "Efficient Waveguide Port Excitation for Symmetric Structures based on
  Conformal Non-uniform Mesh" (IVEC 2023) does; here the whole face's
  mode is solved and checked, which costs little against the run.
- **Plane waves.** Their incident fields have parities of their own: a
  wave along a plane, E along or across it, is even or odd about it.
- **The balance in half runs.** Its face and loss terms are read and
  transformed at every point of the whole grid, half runs included; a
  half run alone could keep the terms below its planes, each counted
  with its images, for about a tenth of its time where the balance is
  recorded.
- **The parts' overhead.** A group's two parts of an eighth step in
  about 1.7 times one run of a quarter, where the cells are the same;
  the per-part updates, ghost fills and pool wakes are the suspects.
- **Memory.** The half runs keep the whole arrays; arrays of the half
  would halve the memory too, at the cost of a Space built per part.
