# Jobs

A job runs one setup of one project. It is built from the project as it is
when submitted and never changes afterwards, so its results stay meaningful
when you keep editing.

## From setup to job

1. The client asks the editor for the **job spec**:
   `GET /api/projects/{id}/setups/{setup_id}/job-spec`. The editor builds
   the model from the current definition (updating the model first is not
   needed) and answers the spec, or `409` `not_runnable` with the issues
   when the setup cannot run.
2. The client posts the spec to the job service: `POST /api/jobs`. The job
   service checks it again, also against its solver's capabilities, and
   answers the queued job (`201`).

```
JobSpec {
    project      the project's saved form, complete and self-contained
    setup        the setup to run
    project_id   the editor's id, a label only (optional)
    excitations  the excitations this job runs, for a part of a split job (optional)
}
```

Anyone can build a spec: it is the [saved project file](files.md) plus a
setup id, so a script can run a project file without the editor.

| Answer | Meaning |
|---|---|
| `201` | Queued |
| `400` `invalid_request` | The spec is invalid, or the setup does not exist |
| `409` `not_runnable` | The setup cannot run; `issues` lists them, the solver's (`unsupported`, `invalid_setting`, `out_of_range`) included |
| `501` `no_solver` | The job service has no solver with the setup's solver id |

Errors are JSON with a `code`, as everywhere; see
[Scripting the API](scripting.md#errors).

`POST /api/jobs/check` takes the same spec and answers, without queueing,
what the setup's solver would refuse: a list of issues, empty when it
accepts the job. General model issues are left to the editor.
`POST /api/jobs/mesh` answers the mesh a run would step on, from the
solver's [mesher](solvers/capabilities.md#meshers).

## States

```
queued ──▶ running ──▶ finished
   │          │  └───▶ failed
   └──────────┴──────▶ cancelled
```

- **Running** carries progress: the phase (`preparing`, `meshing`,
  `solving`, `post_processing`), the fraction done when known, the
  terminal being solved (`{ excitation, mode }`) and a message.
- **Failed** carries the error, such as a material leaving its allowed range
  during the run.
- **Cancelled** jobs have no results.
- **Queued** carries nothing; the job's `queue` tells its place.

## The queue

A job service starts its queued jobs by **priority**, higher first, and
among equal priorities in the order submitted. A job's priority is the
spec's `priority`, 0 by default; `PUT /api/jobs/{id}/priority` with
`{ "priority": 5 }` changes it, and a queued job moves behind every
queued job of its new priority or higher. A running job is never
stopped for another.

A job starts when a worker is free (`--workers`, one by default) and
what it needs fits beside the running jobs, so that it slows none of
them:

- **CPU cores.** A solver says how many its runs keep busy (`cores` in
  its description): all of them, such as the CPU 2D and 3D FDTD, or one,
  such as the 1D solvers and the GPU solvers, whose host thread mostly
  waits. A job of all cores claims all but a quarter of the machine's,
  so jobs of one core still run beside it; two never run at once.
- **The GPU.** A job whose runs fill a GPU (`gpu: whole`) waits until
  its GPU runs nothing; ones that share it (`shared`) run together
  ([Choosing a GPU](services.md#choosing-a-gpu)).
- **Memory.** A job waits while the machine's free memory is below a
  tenth of its memory (at least 1 GiB), and, when free memory is short
  of three times that, while a job just started still prepares or meshes,
  up to 30 s, taking its own. With nothing of the service running, a job
  starts whatever the memory.

A job may start before one queued ahead of it that waits for something
else: a GPU job passes a CPU job waiting for cores. It never passes one
that waits for what it needs too, so a job is not passed for good.

While queued, a job's `queue` gives its `position`, 1 for the next to
start, and what it is `waiting_for`: `worker`, `gpu`, `cores` or
`memory`. Both change as the queue moves, each change a `job` event. The
GUI shows them in the jobs list, "queued 2nd, waiting for CPU cores", and
the job's priority in its details, where it can be changed while the job
has not ended. The **Run** menu sets the priority of the runs started
from it.

## Managing jobs

| Request | Effect |
|---|---|
| `GET /api/jobs` | Every job, newest first; `?project=<id>` for one project's |
| `GET /api/jobs/{id}` | One job |
| `POST /api/jobs/{id}/cancel` | A queued job ends at once; a running one at the solver's next check |
| `PUT /api/jobs/{id}/priority` | Sets the job's priority; a queued job moves in the queue |
| `POST /api/jobs/{id}/rerun` | A new job from the same spec |
| `POST /api/jobs/{id}/combine` | A job combining a finished job's runs (below) |
| `DELETE /api/jobs/{id}` | Deletes the job and its results (cancel a running one first) |

## Combining runs

A finished job that solved its terminals one at a time can be **combined**:
its runs scaled, delayed and summed as if the terminals had been driven
together. The combination is a job of its own, with the source job's
snapshot and setup and a `combination`:

```
POST /api/jobs/{id}/combine  { drives: [Drive], reference_signal? }
Drive { excitation, mode?, amplitude?, delay? }

Job { …, combination: { source, drives, reference_signal? } }
```

The drives are written as a joint setup's are (see
[Solving excitations together](design/simultaneous.md)): amplitude 1 and
delay 0 by default, the delay in the project's time unit. The request is
checked at once:

- `not_combinable` (409): the job has not finished, or is a combination
  itself.
- `not_runnable` (409) with `issues`: a drive's amplitude or delay has an
  issue, a drive is not a terminal the job solved, the job solved its
  terminals together, or the structure is not linear and time-invariant
  (a time-varying material, a diode, or a circuit with a diode or a
  source).

The job then runs in the queue like any other, takes no solver time, and
can be rerun. Its results have `terminal: null`; outputs it cannot form are
named in the results' `warnings`. A combination of a linear structure
equals a joint run of the same drives up to each run's truncation: runs
stopped at −40 dB energy decay differ from a joint run by a few percent
where the signal's spectrum is weak, at −80 dB by less than 0.1 %.

## Parts of a split job

A spec's `excitations` makes the job a **part**: it runs only those of
its setup's excitations, one at a time as the setup would, and the job
lists them in its own `excitations`. Every port stays in the model, driven
or not, so a part's runs are exactly the whole job's runs of the same
excitations. See [Split jobs](design/split-jobs.md).

- `not_runnable` (409): `excitations` is empty, lists one twice, or names
  one the setup does not run, or the setup solves its excitations
  together.
- A part's S-matrix has the full size, but only the columns it ran:
  `driven` lists their terminal indices, and the other columns are NaN.
  Its values are not referred to the reference impedances yet, because
  that takes every column: they stay power waves against each port's own
  impedance until the parts are joined. Touchstone, Z, Y and renormalized
  views of it answer `400`, and combining its runs leaves its
  S-parameters out with a warning.

## Split jobs

`POST /api/jobs/split` splits a job into parts, each running some of its
setup's excitations, so several workers, GPUs or machines solve one
job's runs at once:

```
POST /api/jobs/split  { spec: JobSpec, parts?, services? }

Job { …, parts: [{ job, excitations, service? }] }   the split job
Job { …, excitations, part_of }                      each part
```

- `services` lists the job services that run the parts: addresses such
  as `http://lab:8082`, and `here` for the one asked. By default it alone.
  The one asked is found by its status's `instance` whatever address it
  is listed under, and keeps the split job either way.
- The parts go to the services' workers in turn: every service's first
  worker, then their second, and so on. `parts` caps them; there are never
  more parts than the setup's excitations, which go to the parts in
  order, as evenly as they divide.
- Every other service must answer, be of the same version, and have the
  setup's solver exactly as the one asked has it, so that every part
  meshes alike; else `400` names what differs. Services are called over
  plain `http://` only, and with `--peer` given, only those listed.
- A part on another service is asked about every second; one whose
  service has not answered for a minute fails the split job.
- The split job runs no solver. It is running while its parts are, its
  progress the parts' together ("1 of 2 parts ended"), and does not count
  in the service's load; its parts do.
- Once every part has finished, it **joins** their results into its own:
  each S-matrix column by column, then referred to the reference
  impedances; each part's runs as they are. A run's arrays up to 1 MB are
  copied into the split job; larger ones, such as field monitors, stay
  with their part and are listed with a `location` (`{ job, service? }`).
  Every array is served through the split job all the same: one kept on
  another service is fetched from there when first read, and kept.
- Other outputs of the whole job, which no solver makes one at a time yet,
  come from the first part, with a warning.
- A part that fails or is cancelled fails the split job, naming it, and
  the other parts are cancelled. Cancelling the split job cancels its
  parts.
- Deleting the split job deletes its parts, on other services too. A
  part alone cannot be deleted while its split job exists on the same
  service (`in_use`, 409), since it may keep the split job's arrays; a
  part on another service can, and its large arrays not read yet are
  lost with it.
- Rerunning a split job splits it again over the same services into as
  many parts; rerunning a part runs it as a job of its own.
- `400` when the spec has `excitations`, `parts` is 0, the setup solves
  its excitations together, or a service cannot take parts.

Splitting pays for runs that take long, 3D ones above all. A 1D or small
2D run takes less time than following its parts.

## Mesh passes

`POST /api/jobs/adapt` refines a setup's mesh by passes, as CST's
adaptive mesh refinement does for its transient solver: the job runs
again and again, each pass finer, until its S-parameters stop moving.

```
POST /api/jobs/adapt  { spec: JobSpec, settings?: { factor, tolerance, min_passes, max_passes } }
GET  /api/jobs/{id}/adaptation   the record

Job { …, adapt: true, parts: [{ job, values }] }   the passes' job
```

- Each pass multiplies the setup's `cells_per_wavelength`,
  `cells_per_radius` and `edge_refinement` (those its solver has; one at
  0, off, stays off; one the setup leaves out starts at its default) by
  `factor` once more: the first pass runs the setup as it is. Values
  keep four significant digits.
- After each pass from the second, the record gets its **change**: the
  largest |ΔS| from the pass before, over every S-parameter output, term
  and frequency. The passes have **settled** once a change is at most
  `tolerance`, after at least `min_passes`; they stop **unsettled** at
  `max_passes`, and **stopped** when a pass fails or is cancelled.
- Defaults: factor 1.3, tolerance 0.02, 2 to 5 passes; the factor lies
  above 1 and up to 4, and passes run from 2 to 10. A project without an
  S-parameter output is refused (`400`).
- The passes run one after another on the service asked, each a job of
  its own with the passes' job in `part_of`, listed in `parts` as it
  starts, labeled with its settings in `values`. The record lists each
  pass's settings, state, change and error, and the outcome.
- Once they end, the job's results are the passes' as a
  [sweep's](design/parameter-sweeps.md) points, so their S-parameters
  can be plotted against each other. The job fails when a pass did.
- Cancelling or deleting the job does so to its passes; a restart ends
  the record as stopped.
- The GUI runs them from a setup's Mesh section (*Mesh passes*), and the
  job's details list the passes, each with a *Use* button that writes its
  settings into the setup.

A pass's mesh grows about factor³ in 3D, and its time step shrinks with
its cells: with factor 1.3, each pass takes about three times the last.

## Outdated jobs

A job records the project's **fingerprint** (a hash of its saved form) at
submission. While the open project's fingerprint differs, the job is
outdated: its results are for an earlier version of the project. The editor
sends the fingerprint with every change, so clients see it at once.

## After a restart

Jobs and their results are kept on disk. A job that was queued or running
when the job service stopped becomes failed ("interrupted") at the next
start, and can be rerun.
