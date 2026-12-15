# Simulation setups

A setup says how to run the project: which solver, with which settings, and
which excitations, and which of the solver's diagnostics to keep. A project
can hold several, for example a coarse and a
fine run, or two solvers for comparison. Setups are saved with the project,
so a study is reproducible.

```
Setup { name, setup }

setup { solver, settings?, excitations?, diagnostics? }
```

| Field | Meaning |
|---|---|
| `solver` | The solver's id, such as `fdtd_1d` (lowercase letters, digits, `_`) |
| `settings` | The solver's settings by key; absent ones take the solver's default |
| `excitations` | The excitations to run, by id; absent or `null` means all of them. An empty list is `invalid_reference`. |
| `diagnostics` | The solver's [diagnostics](#diagnostics) to produce, by id; none when absent |

## Settings belong to the solver

The project format knows no solver. Which settings exist, what they mean,
their units, defaults and allowed values are the solver's own: each solver
lists them in its description (see [Solvers](../solvers/capabilities.md#settings)).
A setup only keeps what you wrote:

- a **number** is a constant expression in the project's units, such as
  `"0.01"` for a length in mm, or `"2 * d"`;
- a **choice** is `{ "choice": "<option>" }`.

```json
{ "name": "fine", "setup": {
    "solver": "fdtd_1d",
    "settings": {
      "cells_per_wavelength": "40",
      "min_cell_size": "0.01",
      "stop": { "choice": "energy_decay" },
      "level_db": "-50"
    } } }
```

Leaving a setting out uses the solver's default, which follows the solver
if it changes; write it to pin it.

## Diagnostics

Outputs are what every solver gives the same way. A solver also knows
things about its own run that it normally discards: its mesh and time step,
the materials it actually stepped, how the energy decayed, the raw waves at
the ports. **Diagnostics** keep them. Each solver lists what it offers
(see [Solvers](../solvers/capabilities.md)); a setup asks for some by id,
and the job stores them with its results, under
[Solver data](../results.md#diagnostics).

```json
{ "solver": "fdtd_1d", "settings": { … }, "diagnostics": ["mesh", "energy"] }
```

They are off unless asked for, since some hold a value per time step. An id
the solver does not offer is `invalid_setting` on `diagnostics`; switching
solver keeps the ids the new one also offers. The
[1D FDTD's](../solvers/fdtd-1d.md#diagnostics) are mesh, materials,
materials over time, energy, port signals and excitation.

## Who checks what

- **The editor** checks only what needs no solver: the solver id and keys
  are identifiers, every number is a constant expression (a setting that
  depends on `$t` is `variable_not_allowed`), and the excitation list.
- **The job service** checks everything else against the setup's solver:
  settings it does not take or values of the wrong kind, and diagnostics it
  does not offer (`invalid_setting`),
  values outside their range (`out_of_range`), and features the project uses
  that the solver does not support (`unsupported`). A job that fails these
  is refused with `409`; `POST /api/jobs/check` finds the same issues
  without queueing (see [Jobs](../jobs.md)).

Settings that only apply to a certain choice (the decay level only when
stopping on energy decay) are ignored otherwise.

## In the GUI

The setup form is built from the solver's description: its groups, labels,
units and defaults. A setting left at its default shows "default …" and a
**Set a value** button; **Use default** clears it. Values outside the range
are flagged under the input at once, and the job service's check shows
what the solver does not support. Switching solver keeps the settings the
new solver also takes; settings no solver of the service takes are listed
with a **Remove** button.

**Diagnostics** lists the solver's diagnostics as checkboxes, each with what
it holds, whether it comes per run or once per job, and what it costs. The
solver's settings for them (the 1D FDTD's material sampling step) sit
beneath.
