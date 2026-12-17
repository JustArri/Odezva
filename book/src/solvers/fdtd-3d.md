# 3D FDTD

`fdtd_3d` solves Maxwell's equations by finite differences in the time
domain on a graded rectilinear Yee grid in x, y and z, for
[3D projects](../design/project-3d.md). It is a program of its own,
`odezva-fdtd-3d`, that the job service starts per job
([design](../design/fdtd-3d.md)).

This is phase 1 of five. It takes constant materials (averaged where they
meet, anisotropic along the axes), perfect conductors, every boundary
with a convolutional PML on open faces, plane waves at any angle,
probes, and field monitors at frequencies and at times. Its capabilities
leave out what it cannot step yet: materials that vary in space or time,
dispersion, loss tangents, nonlinearity, lossy metal, waveguide and
discrete ports, elements and sources; a run that needs them fails and
names the material or excitation.

The GUI edits 3D projects' domain, materials and solids but draws no 3D
view yet; the 2D canvas leaves solids out.

## Settings

| Setting | Group | Values | Default |
|---|---|---|---|
| `cells_per_wavelength` | Mesh | a positive number: cells per shortest wavelength in each material | 15 |
| `min_cell_size` | Mesh | a length: no cell is smaller; faces closer together merge | 0.01 mm |
| `max_grading` | Mesh | 1 to 4: how much larger a cell may be than its neighbor | 1.5 |
| `subpixel` | Mesh | 1 to 16: samples per axis over a dual cell where materials meet; 1 staircases | 4 |
| `pml_cells` | Boundaries | 4 to 100: cells of CPML outside each open face | 12 |
| `stop` | Stop | `energy_decay` or `duration` | `energy_decay` |
| `level_db` | Stop | negative dB: the energy decay that stops a run | −40 |
| `time_limit`, `max_time` | Stop | automatic, or the longest simulated time an energy-decay run may take | automatic |
| `duration` | Stop | a time, for `duration` | 10 ns |
| `frequency_points` | Results | frequencies of probe spectra over the frequencies of interest | 1001 |
| `fourier_sampling` | Results | `auto` (four samples per period of the highest frequency), `every_step` or `every` | `auto` |
| `fourier_every` | Results | steps between samples, for `every` | 4 |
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
   merged when closer than `min_cell_size`.
2. Each material asks for cells no longer than its shortest wavelength
   over `cells_per_wavelength` across its bounding box; the background
   asks for it everywhere.
3. Cells grade by `max_grading` at most between neighbors.
4. Open faces add `pml_cells` cells the size of the last one.

The time step is 0.95 of the 3D Courant limit on the smallest cells of
each axis, for the fastest material.

## Materials

Each component takes its material at its own point and, where its dual
cell holds more than one, averages ε (μ for H) over `subpixel`³ samples:
harmonically across the interface and arithmetically along it, weighted
by how far the component points across it. A tangential E inside a
perfect conductor, or on its face, is held at 0 (staircased).

## Plane waves

Plane waves enter through a total-field box two cells inside the open
faces, at any angle; along a face that is not open the box reaches the
wall. The incident field comes from a 1D grid along the direction of
travel, spaced so that its phase velocity matches the 3D grid's along the
wave. A wave must enter through open faces, and the box must lie in the
background. Samples outside the box add the incident field back, so
probes and monitors read the total field everywhere.

## Accuracy

The tests compare against analytic answers:

- a plane wave across a periodic cell and through an open box at three
  angles reaches every probe within 1 % (3 % at oblique angles) of the
  source's pulse, and nothing stays in the grid once it has left;
- a lossy dielectric slab's standing and transmitted waves within 1.5 %
  at 60 cells per wavelength;
- a perfectly conducting sheet reflects everything, within 1 %;
- a conducting and a dielectric sphere scatter symmetrically about their
  planes of symmetry.

## Speed

On 12 threads, a dielectric sphere in an open box of about 0.9 million
points (20 cells per wavelength, 60 mm at 10 GHz) steps at 88 steps a
second; 2 ns takes 17 s, 2.6 s on a GPU
([`fdtd_3d_gpu`](fdtd-3d-gpu.md)) (`cargo test --release -p odezva-solvers-3d
speed -- --ignored --nocapture`).
