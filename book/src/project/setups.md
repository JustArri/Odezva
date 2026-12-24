# Simulation setups

A setup says how to run the project: which solver, with which settings, and
which excitations, which of the solver's diagnostics to keep, and what of
the project it leaves out. A project can hold several, for example a coarse
and a fine run, two solvers for comparison, or variants of the structure. Setups are saved with the project,
so a study is reproducible.

```
Setup { name, setup }

setup { solver, settings?, excitations?, simultaneous?, diagnostics?, disabled?, mesh_rules? }
```

| Field | Meaning |
|---|---|
| `solver` | The solver's id, such as `fdtd_1d` (lowercase letters, digits, `_`) |
| `settings` | The solver's settings by key; absent ones take the solver's default |
| `excitations` | The excitations to run, by id; absent or `null` means all of them the setup does not leave out. An empty list is `invalid_reference`. |
| `simultaneous` | Drives to solve [together](#solving-excitations-together) in one run, instead of one run per terminal |
| `diagnostics` | The solver's [diagnostics](#diagnostics) to produce, by id; none when absent |
| `disabled` | What the setup [leaves out](#leaving-entities-out) of its model: `geometry` (node ids), `elements`, `excitations`, `outputs`, lists of ids, and geometry `tags` |
| `mesh_rules` | [Local mesh refinement](#mesh-rules) over selected geometry, for solvers that take it |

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

## Solving excitations together

With `simultaneous`, one run drives several terminals at once, each its
excitation's signal times an amplitude, starting after a delay and a
phase shift:

```json
{ "solver": "fdtd_1d",
  "simultaneous": {
    "drives": [
      { "excitation": 0 },
      { "excitation": 1, "mode": 1, "amplitude": "-0.5", "delay": "0.2" },
      { "excitation": 2, "phase": "90" }
    ],
    "reference_signal": 2,
    "phase_frequency": "5" } }
```

| Field | Meaning |
|---|---|
| `drives[].excitation`, `mode` | The terminal; `mode` is 0 when absent |
| `drives[].copy` | For an excitation in copy nodes that copy it, one copy by its number; absent, every copy |
| `drives[].amplitude` | Dimensionless, 1 when absent; negative flips the drive |
| `drives[].delay` | A time in the project's unit, 0 when absent; the drive is 0 before it |
| `drives[].phase` | An angle in degrees, 0 when absent: a further delay of φ/(360° f) at the phase frequency f, as CST's phase shift; a negative phase takes its turn up to 360° (−90° as 270°) |
| `phase_frequency` | A positive frequency in the project's unit, where phases are taken; the middle of the frequencies of interest when absent |
| `reference_signal` | The signal spectra are divided by; the first drive's excitation's signal when absent |

- It cannot be given with `excitations` (`conflict`). It needs a drive
  (`invalid_reference`), modes and copies the excitation has
  (`out_of_range`), and each terminal once (`conflict`).
- A drive of a copied excitation ([copies](geometry.md#copies)) drives
  each copy, its amplitude, delay and phase evaluated with that copy's
  `$i`, `$j`, `$k` and `$n`: `{ "excitation": 0, "phase": "-90 * $i" }`
  steers a row by a quarter period per element. The model's setup gives
  one drive per copy, each with its `copy`. Indices of an excitation in
  no copy node that copies it are 0, with a warning.
- Results come once, with `terminal: null`. An S-matrix needs a run per
  port, so a joint run gives [active
  S-parameters and F-parameters](outputs.md#active-s-parameters-and-f-parameters)
  instead.
- Unlike summing single runs, a joint run is right for nonlinear and
  time-varying structures, such as a biased diode driven by a source and a
  port. See [the design](../design/simultaneous.md).
- A solver without the `simultaneous` capability reports `unsupported`.

## Leaving entities out

A setup can run the project **without** some of its parts, so one project
holds several variants that differ only by setup: with and without a
tuning screw, with and without a matching element.

```json
{ "name": "no screw", "setup": {
    "solver": "fdtd_2d",
    "disabled": { "geometry": [1, 4], "elements": [0],
                  "excitations": [2], "outputs": [3] } } }
```

- The setup's model is built as if those entities were not in the project:
  left-out objects fill nothing and do not count for the extent, a
  left-out group or boolean takes everything in it along (a left-out
  operand leaves its boolean without it), and a left-out excitation
  is gone, not just undriven. Solvers never see them. A job keeps the
  whole project in its snapshot, so it still shows what was left out.
- Ids keep their meaning: results and outputs carry the project's ids.
- Each list holds existing ids, once each (400 otherwise). An empty list
  is the same as none. Deleting an entity a setup leaves out takes it off
  the list; replacing the whole geometry empties every `geometry` list.
- A setup can only remove: what the project disables with `enabled: false`
  is gone from every setup, and listing it again changes nothing.
- `tags` leaves out [tags](geometry.md#tags): the nodes of each and what
  is in them, a board's layer and net nodes among them (`layer:F.Cu`,
  `net:GND`), and the elements, excitations and outputs that carry one.
  `disabled: { tags: ["radome", "net:GND"] }` runs without the radome and
  the ground net. A tag that nothing carries leaves nothing out, as tags
  exist only while used; the GUI shows it as "on nothing now".

**Leaving out is not the same as not running.** `excitations` chooses
which excitations are driven; an excitation that is not driven is still in
the run, so a port that is not driven still absorbs at its face and still
measures its waves. A left-out port is not there at all. "S11 with port 2
matched" is `excitations: [p1]`; "S11 without port 2" is
`disabled: { excitations: [p2] }`.

What names a left-out entity is an issue, so nothing asked for by name
disappears silently:

| Reference | Result |
|---|---|
| `excitations` or a drive naming a left-out excitation | `conflict` on `excitations[i]` or `simultaneous.drives[i].excitation` |
| An S-parameter or port-signal output **listing** a left-out port | `invalid_reference` on `ports[i]`: leave the output out too, or list fewer ports |
| An output with `ports` absent | Covers the ports still there |
| A probe, monitor, port or element now outside the smaller domain | `outside_domain` |
| No objects left | `empty_domain` |

A setup that leaves something out is **checked on its own model**: its
entry in the model's `setup_issues` carries `model_issues`, the general
issues of that model, which replace the project's `issues` for it (see
[The model](model.md#setups-that-leave-entities-out)). A broken object the
setup leaves out does not stop it.

## Mesh rules

A rule asks the setup's mesher for finer cells over some geometry: its
`nodes` (ids, with everything in them) and the nodes of its `tags`.

```text
rule { nodes?, tags?, step?, cells_across?, edge_step?, buffer?, ignore? }
```

| Field | Meaning |
|---|---|
| `step` | The largest cell over each selected part's box, a length |
| `cells_across` | At least this many cells across each box, along each axis |
| `edge_step` | Cells of this length around each box's faces |
| `buffer` | How many refined cells reach out around the box and the faces; 3 when absent |
| `ignore` | The selection places no mesh lines of its own: its faces and its materials' wavelengths do not shape the mesh |

Where rules and the global settings overlap, the finest cell wins, and
cells still grade by `max_grading`. Rules live in the setup, not on the
nodes, so a coarse setup and its verify setup can mesh the same geometry
differently. A deleted node leaves every rule. A solver without the
`mesh_rules` capability (today all but the 3D FDTD) reports a setup with
rules as unsupported. Design: [Mesh refinement](../design/mesh-refinement.md).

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
units and defaults. A setting left at its default shows "default …" and
**Set** beside its label; the × there clears it back to the default. Values outside the range
are flagged under the input at once, and the job service's check shows
what the solver does not support. Switching solver keeps the settings the
new solver also takes; settings no solver of the service takes are listed
with a **Remove** button.

**Excitations** runs them **one at a time** (all, or those ticked) or
**together, in one run**: a table of drives, each a terminal with an
amplitude, a delay and a phase, **Add drive**, and the reference
signal; once a drive has a phase, the phase frequency too.

**Leave out** lists the geometry's tags, the geometry tree, the elements,
the excitations and the outputs as checkboxes, with a count of what the
setup leaves out in its header. Ticking a group shows its contents as left
out with it, and ticking a tag its nodes ("with radome"); ticking an
excitation also takes it off the excitations run or driven. The geometry
tree marks what some setup leaves out ("off in 2 setups").

**Mesh rules**, for solvers that take them, lists the setup's rules: each
its chosen nodes and tags (added from *Add geometry…*, removed by their
×), its step, cells across, edge step and buffer (empty leaves one out)
and *Ignore*. *Add a rule* adds an empty one.

**Mesh passes**, under the mesh preview for solvers with cells per
wavelength, runs [mesh passes](../jobs.md#mesh-passes) of the setup with
the factor, tolerance and passes given; the job's details then list each
pass, and *Use* writes a pass's settings into the setup.

**Diagnostics** lists the solver's diagnostics as checkboxes, each with what
it holds, whether it comes per run or once per job, and what it costs. The
solver's settings for them (the 1D FDTD's material sampling step) sit
beneath.
