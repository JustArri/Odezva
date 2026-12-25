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

A run steps below each plane that every drive lies on, each a discrete
port's or a source's path wholly in the plane: such a drive is
tangential there, so its field is even. A dipole fed at its center steps
a quarter of the grid. Runs whose drives lie off a plane step the whole
grid, as do Bloch-periodic runs, runs with ferrites, models with
waveguide ports and plane waves. Each run that steps less notes it
(`excitation 'feed' stepped half the grid or less: it mirrors through
x = 20 mm (magnetic wall), y = 20 mm (magnetic wall)`).

On a centered dipole in a 40 × 40 × 60 mm box (15 cells per wavelength
at 10 GHz, 3 ns, the whole box monitored) the quarter run takes 4.95 s
against 10.0 s on the CPU and 1.68 s against 2.55 s on the GPU, with
S₁₁ and the monitor alike to 2·10⁻¹⁵ (CPU) and 5·10⁻⁷ (GPU)
(`a_dipole_on_two_mirror_planes_steps_a_quarter_of_the_grid_alike`).
Setup and the whole-box monitor take a share no plane halves; larger
grids gain more.

## Still to come

- **Drives off the planes.** The even and odd parts each with the drive
  folded, J = ½(J(p) ± J(m(p))) below the plane, joined before the
  results are finished (`TimeRun::join_part`, as `join_imaginary` joins
  a Bloch run's parts). Quadratic outputs per point (power flow through
  part of a surface) cannot be joined and run whole.
- **Port pairs.** Mirrored ports share their even and odd runs: two
  half runs give both columns of the S-matrix.
- **Waveguide ports and plane waves.** Their modes and incident fields
  have parities of their own; a port cut by the plane launches and reads
  half its face. A port on a symmetry plane in a conformal non-uniform mesh,
  with its half mode's power and impedance by wall type, is treated in
  "Efficient Waveguide Port Excitation for Symmetric Structures based on
  Conformal Non-uniform Mesh" (IVEC 2023); the group-theory bookkeeping
  for joining parts back, in "Symmetry-Induced Decoupling of
  Electromagnetic Integral Operators" (IEEE TAP 2026).
- **Memory.** The half runs keep the whole arrays; arrays of the half
  would halve the memory too, at the cost of a Space built per part.
