# Solvers, capabilities and settings

Solvers live in the job service. Each describes itself:

```json
{
  "id": "fdtd_1d",
  "name": "1D FDTD",
  "version": "0.0.0",
  "description": "Finite differences in the time domain on a non-uniform grid along z, one excitation at a time.",
  "capabilities": { … },
  "settings": [ … ],
  "diagnostics": [
    { "id": "energy", "name": "Energy", "per_terminal": true, "cost": "small",
      "description": "The electromagnetic energy in the domain over time, …" }
  ]
}
```

`GET /api/solvers` on the job service lists them. Setups name their solver
by `id`, and ask for its `diagnostics` by theirs (see
[Setups](../project/setups.md#diagnostics)): `per_terminal` says whether one
comes per run or one per job, `cost` how large it is.

A solver whose runs step on a GPU says how in `gpu`: `shared` when
several runs share one well, `whole` when one run fills it, which a job
service then runs alone on its GPU ([job service](../services.md)). CPU
solvers leave it out.

How many CPU cores its runs keep busy it says in `cores`: `one` for a
solver on one thread or one that mostly waits on a GPU; left out, all of
them. A job service runs no more at once than its machine has
([The queue](../jobs.md#the-queue)).

## Meshers

A solver that discretizes the structure names its mesher in `mesher`.
`GET /api/meshers` lists them, each described like a solver: `id`, `name`,
`version`, `description`, `settings`, and `capabilities`:

| Capability | Meaning |
|---|---|
| `dimensions` | Project dimensions it meshes |
| `cells` | `rectilinear` (intervals, rectangles or bricks on lines along the axes) or `tetrahedral` |
| `graded` | Cells of different sizes, each region as fine as its material needs |
| `conforming` | Object edges fall on mesh nodes rather than inside cells |

A setup gives the mesher's settings among its solver's: the solver lists
them first, so a setup has one flat set of settings whatever meshes it.

`POST /api/jobs/mesh` takes a job spec, checks it as a submitted one, and
answers the mesh a run would step on, without solving: the same result as
the solver's `mesh` diagnostic, with its arrays inline. For the 1D FDTD:

```json
{
  "id": "mesh", "name": "Mesh", "terminal": null,
  "values": {
    "cells": { "value": 115, "unit": "" },
    "dt": { "value": 4.527e-12, "unit": "s" },
    "fewest_cells_per_wavelength": { "value": 20.24, "unit": "" },
    …
  },
  "arrays": {
    "cell_size": { "shape": [115], "unit": "m", "dtype": "real", "values": [ … ], "axes": ["cell_z"] },
    …
  }
}
```

A solver without a mesher answers `422 unsupported`; a structure the mesher
cannot mesh, `409 not_runnable` with the reason. The setup page's
**Preview mesh** shows the counts, cell sizes and time step from it, and
for each time monitor how often it takes a snapshot, its points and its
memory.

## Capabilities

| Capability | Meaning |
|---|---|
| `dimensions` | Project dimensions it handles (`one`, `two`, `three`) |
| `boundaries` | Boundary conditions it implements (`electric`, `magnetic`, `open`, `periodic`) |
| `shapes` | Shape types it fills (`box`, `polygon`, `path`, `circle`, `ellipse`, `ring` in 2D; `sphere`, `ellipsoid`, `cylinder`, `cone`, `torus`, `extrusion`, `revolve` in 3D); boxes only when absent |
| `booleans` | Booleans of shapes ([geometry](../project/geometry.md#booleans)) that subtract or intersect; unions of shapes, as [copy nodes](../project/geometry.md#copies) make, every solver takes |
| `sheets` | [Sheets](../project/geometry.md#sheets-and-wires): conductors of no thickness |
| `wires` | [Thin wires](../project/geometry.md#sheets-and-wires), by their radius |
| `meshes` | [Triangle meshes](../project/geometry.md#triangle-meshes), such as imported STL files |
| `time_varying_materials` | Material properties that use `$t` |
| `space_varying_materials` | Material properties that use `$x`, `$y` or `$z` |
| `dispersion` | Debye, Lorentz and Drude terms |
| `lumped_elements` | [Lumped elements](../project/elements.md) |
| `diodes` | [Diode elements](../project/elements.md#diodes), with `lumped_elements` |
| `touchstone_blocks` | [Touchstone blocks](../project/elements.md#touchstone-blocks), one-port, with `lumped_elements`, by their fitted admittance |
| `multiport_blocks` | [Multiport blocks](../project/elements.md#multiport-blocks), 2 to 8 ports on paths of edges, with `touchstone_blocks` |
| `circuits` | [Circuits](../project/elements.md#circuits), netlists with one pin, with `lumped_elements` |
| `simultaneous` | [Excitations solved together](../project/setups.md#solving-excitations-together) in one run |
| `mesh_rules` | [Mesh rules](../project/setups.md#mesh-rules): local refinement over selected geometry |
| `fixed_mesh` | Job specs' `mesh_lines`, kept as an optimization's [fixed mesh](../project/sweeps-optimizations.md#keeping-the-mesh-fixed) |
| `loss_tangent` | [Loss tangents](../project/materials.md#loss-tangent), electric and magnetic |
| `anisotropic_materials` | [Per-axis properties](../project/materials.md#anisotropy) |
| `lossy_metal` | [Lossy metal](../project/materials.md#lossy-metal), by its surface impedance |
| `nonlinear_materials` | [Nonlinear](../project/materials.md#nonlinear) χ⁽²⁾ and χ⁽³⁾ |
| `ferrites` | [Magnetized ferrites](../project/materials.md#ferrite), the Polder tensor |
| `dispersion_tables` | [Dispersion tables](../project/materials.md#dispersion-table), by their fitted poles |
| `output_bands` | [Absolute spectra](../project/outputs.md#absolute-spectra) over a probe's band |
| `conversion` | [Conversion](../project/outputs.md#conversion) functions and matrices |
| `excitations` | Excitation types (`plane_wave`, `waveguide_port`, `discrete_port`, `voltage_source`, `current_source`, `current_density`, `field_source`) |
| `signals` | Signal types (`gaussian`, `modulated_gaussian`, `gaussian_pulse`, `ricker`, `tone_burst`, `sine`, `expression`) |
| `outputs` | Output types (`field_probe`, `field_monitor_frequency`, `field_monitor_times`, `s_parameters`, `energy_balance`, `port_signals`, `far_field`, `surface_monitor`, `voltage`, `current`) |

## Settings

Each setting a solver takes:

| Field | Meaning |
|---|---|
| `key` | What setups store it under |
| `label`, `description` | For people |
| `group` | A heading, such as `Mesh` or `Stop` |
| `when` | `{ key, values }`: applies only while the choice `key` is one of `values` |
| `kind` | What it takes (below) |

| `kind.type` | Fields | Setup value |
|---|---|---|
| `number` | `quantity`, `unit?`, `default`, `min?`, `max?` | an expression in the project's unit for `quantity` |
| `integer` | `default`, `min?`, `max?` | an expression with a whole-number value |
| `choice` | `options` (`value`, `label`), `default` | `{ "choice": value }` |

Number defaults and limits are in SI units; a limit is `{ value, inclusive }`.
`unit` is shown beside a dimensionless number, such as `dB`.

## Checks

The editor knows no solvers. The **job service** checks every submitted
job against the solver it names, whoever sent it, and refuses with `409`
and a list of issues, each naming its target and field:

| Code | Meaning |
|---|---|
| `unsupported` | The project uses something the solver lacks |
| `invalid_setting` | A setting the solver does not take, or a choice where it wants a number (or the other way round), or an option it does not have; a diagnostic it does not offer |
| `out_of_range` | A value outside the setting's limits, or not whole for an integer |
| `unevaluable` | A setting without a constant value |

Only the excitations a setup selects are checked, and only materials,
signals and outputs that are used. `POST /api/jobs/check` answers the same
issues without queueing the job; a worker checks once more before running.

So a project is never wrong for having a feature some solver lacks; it is
just not runnable with that solver.

## In the GUI

The Solvers page (the chip icon in the top bar) gives each hosted solver a
card of its own. Closed, as all start, a card shows the solver's name,
version, id, dimensions, how many excitation and output types it takes,
and its description; **Expand all** opens every card, and a link to
`#solver-<id>` or `#mesher-<id>` opens that one. Open, it shows its mesher, what it supports by group
(dimensions, shapes, boundaries, materials, elements, excitations, signals,
outputs), with what it lacks listed faintly under each group, and its
settings. There is no table comparing solvers: each is a separate program
reporting its own capabilities, and a column per solver would not scale.
Meshers have cards of their own below, closed the same way. Each setup shows which solver runs
it, or warns that the job service has no solver with its id.
