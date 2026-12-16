# Meshers

A solver needs the structure discretized before it can step or assemble
anything. Until now the 1D FDTD meshed inside its run, with its mesh
settings among its own and the mesh visible only as a diagnostic of a
finished job. Meshers make the discretization a described part of the job
service, so that a client can see what a setup will be solved on before
spending a run on it, and so that 2D and 3D solvers, which will share
meshers, have one place to describe them.

## Description

`MesherInfo` mirrors `SolverInfo`: `id`, `name`, `version`, `description`,
`settings` (the same `SettingSpec`s) and `capabilities`:

- `dimensions` it meshes;
- `cells`: `rectilinear` or `tetrahedral`;
- `graded`: cells of different sizes, each region as fine as its material
  needs;
- `conforming`: object edges on mesh nodes.

`SolverInfo` gains `mesher`, the id of the mesher it uses, or none. The
runtime's `Solver` trait gains `mesher()`, and a `Mesher` trait has `info()`
and `mesh(input)`, which returns the mesh as a `DiagnosticResult`: the same
values and arrays as the solver's `mesh` diagnostic.

`GET /api/meshers` lists the meshers of the service's solvers, each once.
`POST /api/jobs/mesh` takes a job spec, checks it exactly as a submitted
job (capabilities, settings, the setup's solver), and answers the mesh.

## Settings stay flat

A setup keeps one set of settings. The solver lists its mesher's settings
first among its own, and the mesher lists them again on its own card. The
alternative, a `mesher` block in each setup, would split one setup over two
schemas and need a format change for every existing project, without
letting a setup pick another mesher for its solver: a 1D FDTD steps only on
its rectilinear mesh. Once a solver can choose among meshers, the choice
becomes a setting of the solver and the chosen mesher's settings apply.

## The 1D mesher

`rectilinear_1d`: breakpoints at every object edge, merged when closer than
`min_cell_size`, and uniform cells between them no longer than the
shortest wavelength in their material over `cells_per_wavelength`. It is
graded and conforming. Meshing needs the materials and the highest
frequency, so it evaluates the same problem a run does, up to the grid and
its time step.

## Elsewhere

- **CST** keeps mesh properties (lines per wavelength, lower mesh limit,
  …) global to a project, apart from solver settings; the active mesh type
  follows the chosen solver, and the mesh view shows the mesh before a
  run. We follow it in describing meshers apart and in previewing the
  mesh, but keep the settings in the setup, since our setups are the unit
  a job runs and two setups may mesh differently.
- **COMSOL** has mesh sequences as separate nodes a study refers to, built
  on demand. That suits finite elements, where one mesh serves many
  studies; it would make every 1D FDTD setup point at a mesh node for no
  gain.
- **openEMS** has no mesher of its own beyond helper scripts that place
  mesh lines; the mesh is part of the simulation script.
- **Meep** chooses its grid from one `resolution` per simulation, with no
  separate mesher.

## In the GUI

The Solvers page lists meshers on cards of their own, with their
capabilities and settings, and each solver card names its mesher. A
setup's Mesh group has **Preview mesh**, which meshes the updated model and
shows the cell and node counts, the range of cell sizes, the fewest cells
per wavelength at the highest frequency, and the time step. The preview
clears when the setup or the model changes.

The geometry view draws the mesh too, to tune it by eye: its mesh button
meshes the updated model with a setup (the first, or one picked above the
view) and draws a line at every node, shading the PMLs outside the extent.
A strip under the objects colors each cell by its cells per wavelength at
the highest frequency: 20 or more fine (green), 10 to 20 coarse (amber),
fewer poor (red), the usual FDTD rule; a run of cells shows its sizes and
resolution on hover. It meshes again when the model or the setup changes,
and waits for an update after an edit. 2D will draw its mesh lines on the
canvas the same way.

## Tests

- The 1D FDTD names `rectilinear_1d`, lists every one of its settings, and
  `POST /api/jobs/mesh`'s mesh equals the `mesh` diagnostic of a run of the
  same spec.
- A solver without a mesher lists no meshers and refuses to mesh.
