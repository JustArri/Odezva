# Solvers, capabilities and settings

Solvers live in the job service. Each describes itself:

```json
{
  "id": "fdtd_1d",
  "name": "1D FDTD",
  "version": "0.0.0",
  "description": "Finite differences in the time domain on a non-uniform grid along z, one terminal at a time.",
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

## Capabilities

| Capability | Meaning |
|---|---|
| `dimensions` | Project dimensions it handles (`one`; later `two`, `three`) |
| `boundaries` | Boundary conditions it implements |
| `time_varying_materials` | Material properties that use `$t` |
| `space_varying_materials` | Material properties that use `$x`, `$y` or `$z` |
| `dispersion` | Debye, Lorentz and Drude terms |
| `lumped_elements` | [Lumped elements](../project/elements.md) |
| `diodes` | [Diode elements](../project/elements.md#diodes), with `lumped_elements` |
| `touchstone_blocks` | [Touchstone blocks](../project/elements.md#touchstone-blocks), one-port, with `lumped_elements`, by their fitted admittance |
| `circuits` | [Circuits](../project/elements.md#circuits), netlists with one pin, with `lumped_elements` |
| `simultaneous` | [Excitations solved together](../project/setups.md#solving-excitations-together) in one run |
| `loss_tangent` | [Loss tangents](../project/materials.md#loss-tangent), electric and magnetic |
| `anisotropic_materials` | [Per-axis properties](../project/materials.md#anisotropy) |
| `lossy_metal` | [Lossy metal](../project/materials.md#lossy-metal), by its surface impedance |
| `nonlinear_materials` | [Nonlinear](../project/materials.md#nonlinear) χ⁽²⁾ and χ⁽³⁾ |
| `dispersion_tables` | [Dispersion tables](../project/materials.md#dispersion-table), by their fitted poles |
| `output_bands` | [Absolute spectra](../project/outputs.md#absolute-spectra) over a probe's band |
| `conversion` | [Conversion](../project/outputs.md#conversion) functions and matrices |
| `excitations` | Excitation types (`plane_wave`, `waveguide_port`, `discrete_port`, `voltage_source`, `current_source`, `current_density`, `field_source`) |
| `signals` | Signal types (`gaussian`, `modulated_gaussian`, `gaussian_pulse`, `ricker`, `tone_burst`, `sine`, `expression`) |
| `outputs` | Output types (`field_probe`, `field_monitor_frequency`, `field_monitor_times`, `s_parameters`, `energy_balance`, `port_signals`) |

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

The Solvers page (the chip icon in the top bar) lists the hosted solvers
with their settings, and a table of their capabilities. Each setup shows
which solver runs it, or warns that the job service has no solver with its
id.

## Future: meshers

Meshers could be described the same way: a solver or a setup would pick
one, the job service would list them with their capabilities and settings,
and clients could ask a job for its resulting mesh.
