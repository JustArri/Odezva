# How a project works

## Structure

```
Project
├── name
├── units                         the units expressions are written in
├── frequencies_of_interest       the band of interest
├── parameters                    named expressions
├── materials                     the material library
├── domain                        dimension, background, padding, boundaries
├── geometry                      a tree of objects, sheets, wires, meshes and boards,
│                                 in groups, booleans and copy nodes
├── elements                      lumped elements, diodes, Touchstone blocks, circuits
├── signals                       waveforms
├── excitations                   plane waves, ports, sources, current densities and field
│                                 sources, each with a signal
├── outputs                       probes, field monitors, S-parameters, far fields, …
├── setups                        a solver id with its settings, each
├── sweeps                        parameter values to run a setup at
└── optimizations                 parameters' bounds and goals to search a setup over
```

Every entity in a collection has a stable numeric **id** and a **name**
unique within its collection. The API addresses entities by id; names are
for people and messages.

## Physics, not numerics

A project describes the physical problem only:

- Materials are constitutive properties, not update coefficients.
- Boundaries are physical conditions. "Open" means radiation escapes; how a
  solver achieves that (a PML, an absorbing condition) is its own business.
- Excitations and outputs are physical requests: "a plane wave from z-min",
  "the electric field at z = 20 mm".
- Solver settings live in [setups](setups.md), so one project can be run in
  several ways.

## Edits and the model

Editing a project is cheap: every edit is checked on its own (a syntax error
in an expression, a reference to a material that does not exist), and one
that changes the model marks the project **dirty**. Renaming the project,
and editing sweeps and optimizations, leaves the model as it was. The full check of the whole project runs when you
**update the model** (`POST /api/projects/{id}/model/update`). The model is
the evaluated project in SI units with a list of **issues**, everything that
would stop a run. See [The model and its issues](model.md).

A job is always built from the current definition, so you never need to
update the model before running; the job service rebuilds and checks it
anyway.

## Revision, fingerprint and saving

- The **revision** counts edits since the project was opened.
- The **fingerprint** is a hash of the project's saved form. A job records
  the fingerprint it was submitted with, so a client can tell when a job is
  outdated: the project's fingerprint differs from the job's.
- A project is **unsaved** while its fingerprint differs from the one last
  saved or loaded. Undoing back to the saved state makes it saved again.

## What the model checks, and what it does not

The project never forbids a feature just because a solver lacks it. A
time-varying material is a valid project; a setup for a solver that cannot
handle it reports an `unsupported` issue instead. Other setups of the same
project can still run.
