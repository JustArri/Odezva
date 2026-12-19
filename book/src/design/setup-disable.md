# Leaving entities out of a setup

A setup can **leave out** some of the project's entities: geometry objects
and groups, lumped elements, excitations and outputs. One project then
holds several variants that differ only by setup, such as the filter with
and without its tuning screw, or the line with and without its matching
element, each run and compared side by side.

## What other tools do

- **CST** (Time Domain solver): a run picks which ports and modes it
  excites, as our `excitations` does, but the structure is one per
  project. Variants are parameter sweeps, or copies of the project (one
  per variant) gathered in a Simulation Project.
- **Feko** splits a model into *global* parts (geometry, media) and
  *configurations*: each configuration has its own sources, loads and
  requests (outputs). A part can be excluded from the model, globally,
  and only if no port, source or load lies on it.
- **COMSOL**: each study step can "modify the model configuration": it
  disables physics features (ports, boundary conditions, sources) for
  that step only. Geometry is not switched per study; that takes a
  geometry sequence of its own.
- **HFSS** marks objects *non-model*: drawn but ignored by the mesher,
  for every setup. Excitations are switched for post-processing only.
- **Inventor**, **SolidWorks Simulation**: "exclude from simulation" on
  a component or body, per study.
- **Meep**, **openEMS**: scripts, so a variant is an `if`.

Feko and COMSOL switch what drives and measures per run, Inventor and
SolidWorks switch bodies per study; none does both on one list. We do,
since every kind we switch is equally cheap to leave out of a model.

## The setup

```
setup { solver, settings?, excitations?, simultaneous?, diagnostics?, disabled? }

disabled { groups?, objects?, elements?, excitations?, outputs? }   lists of ids
```

```json
{ "name": "no screw", "setup": {
    "solver": "fdtd_2d",
    "disabled": { "geometry": [4], "elements": [1], "outputs": [3] } } }
```

- Each list holds ids of that kind; an absent or empty list leaves
  nothing of that kind out. A setup with nothing left out saves no
  `disabled`, so existing project files are unchanged; the field is
  optional and the format stays at version 1.
- Ids must exist and appear once: an unknown or repeated id is refused
  (400, `invalid_request`), as other references to missing entities are.
  Files are checked on load.
- **Deleting** an entity a setup leaves out removes it from the list, and
  the editor publishes the changed setups. Replacing the whole geometry
  empties every `geometry` list, since the ids then name new nodes. Leaving out what no longer exists means
  nothing, so it does not block the deletion, unlike references that use
  an entity.

### Which kinds, and why not others

| Kind | Left out |
|---|---|
| `geometry` | A geometry node: an object no longer fills its region or counts for the extent; a group or boolean takes everything in it along. Separate `groups` and `objects` lists until the [geometry tree](geometry-tree.md)'s phase 1 |
| `elements` | The lumped element, its circuit and any Touchstone block it alone used |
| `excitations` | The excitation as a whole: a port is no longer a port at all |
| `outputs` | The output: no results for it |

Not switchable: **materials, signals and Touchstone blocks** are libraries
and already reach the model only when something uses them; leaving out
their users leaves them out. **Parameters** are not entities to leave out;
setting their values per setup is a separate feature (per-setup parameter
overrides) that this one prepares for. The **domain** and the
**frequencies of interest** are one per project.

## The Enabled flag and the excitation list

There are three switches, each with its own meaning:

- **`enabled: false`** on an object or group leaves it out of **every**
  setup: the project's own default. A setup cannot bring back what the
  project disables, so `disabled` only ever removes. A variant that adds
  a part keeps the part enabled and its base setup leaves it out.
  Listing a disabled object again is allowed and changes nothing.
- **`disabled.excitations`** takes an excitation out of the structure.
- **`excitations`** (or `simultaneous`) chooses which of the excitations
  still there are **driven**. An excitation that is not driven is still
  in the run: a port that is not driven still absorbs at its face and
  still measures its waves, so it still belongs to every S-parameter
  output. A disabled port is gone: its face is whatever the boundary is.

So "S11 with port 2 matched" is `excitations: [p1]`, and "S11 with no
port 2" is `disabled: { excitations: [p2] }`.

- `excitations` absent or `null` means all excitations the setup does not
  leave out.
- Naming a left-out excitation in `excitations` or in a drive is a
  `conflict` on that field (`excitations[i]`,
  `simultaneous.drives[i].excitation`). The reference signal is a signal,
  not an excitation, so it stays as it is.
- Objects and groups keep `enabled` and gain nothing new. Elements,
  excitations and outputs get no project-wide `enabled` here; a setup
  list covers the need, and the flag can come later if it is missed.

## The model a solver receives

A job's spec stays as it is: the whole project in its saved form plus the
setup's id. Nothing is stripped from the snapshot, so a job still shows
the project exactly as submitted, left-out parts included, and the GUI
can show what a job left out.

What changes is **the model built from it**. `JobSpec::model()` (and the
unchecked `build_model()`, the mesh and check endpoints and combinations)
builds the model **for the job's setup**: as if the left-out entities
and everything that cascades from them (below) were not in the project.
Every solver gets its model through these functions, so **no solver
changes**: a solver cannot tell a left-out object from one never drawn.

- Ids are kept: the model's lists are in id order already and simply skip
  left-out ids, so results, terminals and outputs keep the ids of the
  project.
- The extent, the materials and signals the model carries, the
  overlap and placement checks are all those of the setup's model. A
  variant without the outermost object has a smaller domain.
- The model's setup (`ModelSetup`) carries its `disabled` resolved: the
  groups expanded into their objects, and every entity that cascades.

The editor's own model (`GET /model`) stays the model of the whole
project, as today, so the geometry view and the issues are not tied to
one setup.

## References to a left-out entity

What a left-out entity contains or owns goes with it; what merely names it
is an issue, so nothing a user asked for by name disappears silently.

| Reference | Result |
|---|---|
| An object or group in a left-out group | Left out with it |
| A signal, material, Touchstone block only left-out entities use | Not in the model, as any unused library entry |
| An S-parameter or port-signal output with `ports` absent | Covers the ports still there; none left is `invalid_reference`, as for a project with no ports |
| An S-parameter or port-signal output **listing** a left-out port | `invalid_reference` on `ports[i]`: leave the output out too, or list fewer ports |
| The setup's `excitations` or a drive | `conflict`, above |
| A probe, monitor, port, element or source now outside the smaller domain | `outside_domain`, as for any position |
| No objects left | `empty_domain` |

Outputs name nothing but ports today. A later reference that names a
switchable entity (a monitor on an object, say) follows the same rule:
cascade what is owned, report what is named.

## Issues

A setup that leaves nothing out is checked as today. A setup that leaves
something out is checked **on its own model**, since a left-out entity
can carry issues that then no longer matter (a broken object in the
variant without it), and leaving things out can raise new ones
(`empty_domain`).

```
setup_issues: [ { setup, issues, model_issues? } ]
```

- `model_issues` is present when the setup leaves something out: the
  general issues of its own model. For that setup it **replaces** the
  model's `issues`: a setup can run when its `issues` are empty and so
  are its `model_issues`, or the general `issues` when it has none.
  `Model::can_run` and the GUI follow this rule; scripts read
  `setup_issues` alone.
- `issues` keeps the setup's own issues, the references above included.
- **Warnings** stay those of the whole project: they never block a run,
  and a warning of a left-out entity still tells something about the
  project.
- The editor builds one extra model per distinct `disabled` among its
  setups, at the same update. The models share nothing but the
  definition, so a project with many variants pays that many builds;
  Touchstone and dispersion fits are the expensive part, and they can be
  cached by their input if that shows.

## HTTP API and scripts

No new endpoints: `disabled` is a field of the setup, sent with
`POST /api/projects/{id}/setups` and replaced with the setup in `PATCH`,
as `excitations` is. Info gives it back as stored.

A study over variants is then a loop:

```python
for name, left_out in variants.items():
    setup = post(f"{p}/setups", {"name": name, "setup": {
        "solver": "fdtd_2d", "disabled": {"geometry": left_out}}})
    spec = get(f"{p}/setups/{setup['id']}/job-spec")
    jobs.append(post(f"{runtime}/jobs", spec))
```

Agents see why a variant cannot run in its `setup_issues` entry, with the
same codes and fields as everywhere.

## In the GUI

The setup form gains a **Leave out** section, collapsed when the setup
leaves nothing out, with its count in the header ("Leave out: 2 objects,
1 output"):

- The **geometry tree** as checkboxes, groups and objects in their order.
  Ticking a group ticks its contents, which show as implied rather than
  stored. Objects the project disables are shown unticked and dimmed,
  with "disabled in the project".
- **Elements**, **excitations** and **outputs** as lists of checkboxes.
  Ticking an excitation the setup drives removes it from the driven list
  or the drives, saying so; the drive table offers only excitations
  still there.
- The setup's `setup_issues` show under it as today, the model issues of
  its variant included.

The geometry tree marks objects and groups some setup leaves out ("off in
2 setups", the setups named on hover). Marks in the other lists, and
showing the geometry view as one setup's variant, are later steps.

## Tests

- A model built for a setup that leaves out an object, a group with two
  objects inside, an element, an excitation and an output has none of
  them, keeps every other id, and has the extent of what is left.
- `JobSpec::model()` of that setup equals the model built for it; a 1D
  FDTD run with a left-out slab gives the same result as a project
  without the slab, and the job's snapshot still holds the slab.
- `excitations: null` resolves to the excitations still there; listing,
  driving or taking the reference signal from a left-out excitation is a
  `conflict`.
- An S-parameter output without `ports` covers only the ports still
  there; one listing a left-out port is `invalid_reference`.
- A broken object left out: the general `issues` name it, the setup's
  `model_issues` do not, and the setup can run. Leaving out every object
  gives `model_issues` with `empty_domain`.
- Unknown ids are refused; deleting a left-out entity removes it from the
  list; a project file without `disabled` loads and saves unchanged.
- GUI: the Leave out section saves `disabled`, ticks a group's contents
  and shows the count.
