# Split jobs

Status: proposed on 2026-12-20; the choices below were made with the user
that day, and all four phases were built the same day.

A setup with several ports runs one excitation at a time, so a four-port
3D run is four solves in a row. With several job services
([Several job services](job-services.md)) those solves could run side by
side. A **split job** sends parts of one job to several services and joins
their results into one job, as if one service had run them all.

## What others do

- **CST**'s distributed computing splits a job "by port and mode" or by
  frequency, and a parameter sweep by point, across its DC Solver
  Servers; the Main Controller hands out the parts and the front end
  gathers every result back into the project.
- **Tidy3D** runs every simulation in its cloud; a `Batch` of
  simulations is a client-side list, and a `ComponentModeler` (S-matrix)
  runs one simulation per port as a batch and assembles the matrix in
  the client.
- **openEMS** runs one excitation per simulation and leaves combining
  them to the user's script.

The S-matrix by columns, one per excited port, is what they all split.
Odezva's results already keep one column per terminal run, so it needs
no new physics.

## Decisions

Made on 2026-12-20:

- **A part is one or more runs**: some of the setup's excitations, each
  with all its modes. Frequency ranges came on 2026-12-20 too, as
  [band parts](#band-parts). A [parameter sweep](parameter-sweeps.md)
  follows its points as a group job follows its parts, each point a
  whole job.
- **A job service coordinates.** The client submits the job once, to one
  service, with the services to use. That service keeps a **group job**,
  which sends the parts to the others and to itself, follows them, and
  joins their results. It survives the GUI or the agent going away. The
  services then call each other over HTTP, which they did not before.
- **Small results are joined; large ones stay.** The group job pulls the
  small arrays (S-matrix columns, probes, port signals, energy balance)
  and writes them as its own. A field monitor or far field stays on the
  part that made it, and the group's results point to it there. Nothing
  passes through the editor.
- **Only when asked.** A plain Run never splits. The GUI's Run offers
  **Split across services**, and `run_setup` over MCP takes `split`.

## A part

A job spec gains an optional `excitations`: the excitations this job runs,
a subset of those its setup runs. The job service builds the model as
ever, then restricts the setup's run list to them, as the setup's own
`excitations` does. So a part is an ordinary job:

```json
{ "project": { … }, "setup": 0, "excitations": [2, 3] }
```

- Every port is in every part's model, driven or not, so an undriven port
  absorbs and measures in each part as it would in the whole job.
- A part's S-matrix holds the columns of the terminals it ran. The
  others are NaN, not zeros: `driven` lists the columns it has.
- Referring S to the reference impedances (`S' = C (S − Γ)(I − Γ S)⁻¹
  C⁻¹`) mixes the columns, so a part cannot do it alone. Its columns stay
  power waves against each port's own impedance, which the matrix's
  fields already give (`own_at`, `references_at`), and joining
  renormalizes the whole matrix. Until then the job service refuses
  network views of it (400), and combining its runs leaves S out.
- Parts must be meshed alike. A part runs the same project snapshot and
  setup, so the mesh is the same when the solvers are: the group job
  refuses to split unless every service has the setup's solver at the
  same version (`GET /api/solvers`).
- `excitations` that is empty, lists one twice, or names one the setup
  does not run is refused (`not_runnable`, 409), as is a part of a setup
  that solves its excitations together.
- A part's other results, per-run probes and monitors, are exactly the
  whole job's of the same runs (tested in the 1D FDTD).

## Band parts

Built on 2026-12-20, after the four phases, for Bloch-periodic cells. A
plane wave crossing periodic faces at an angle keeps one wavenumber
along them, the one of its angle at the center frequency, so its angle
drifts across the band: 20° at 6.5 GHz is 33.8° at 4 GHz and 14.6° at
9 GHz. The FDTD solvers warned of it and said to run one band per angle;
they now say to split by band. A **split by band** does that: `POST /api/jobs/split` with `by: band`,
the GUI's **Split by frequency**, `run_setup`'s `split_by: "band"`.

- **A part solves a slice** of the job's frequency points: the n points
  from start to end divided in order among the parts, at least two each,
  their counts differing by one at most, so together they are exactly
  the whole job's points. Each part runs every excitation (any setup,
  one solving its excitations together too) with `band` in its spec:
  the slice's first and last point, its count, and the whole band's end.
- **The slice stands in for the frequencies of interest** in the part's
  model: excitations' default pulses cover the slice, a Bloch run's
  wavenumber is the slice center's, and the solver's frequency points
  are the slice's. The project snapshot is untouched.
- **The mesh stays the whole band's** (`mesh_frequency` in the model):
  cells per wavelength are counted at the whole band's end, so every
  part meshes alike and the slices meet without a seam from the mesh.
- **Only solvers with `frequency_points`** split by band; the frequencies
  of interest must not vary.
- **Joining**: each spectrum (S-matrices, spectra, active S-parameters,
  energy balances) is its parts' slices one after another; an output at
  one frequency (a monitor's phasor, a far field) comes from the part
  whose slice holds it; an output in time (probes, port signals, series)
  from the first part, with a warning, since each part ran its own
  pulse. An energy balance's totals over the run and an S-matrix's
  conversion are left out, with a warning. Powers per frequency follow
  each part's pulse, so they may step between slices; their ratios, and
  S, do not.
- **Tested**: a 1D FDTD job split in two gives the whole job's S-matrix
  to 10⁻⁴ at every point, with both runs stopping 100 dB down (at the
  default depth each run's truncation differs by some 10⁻³); and three
  slices of an oblique slab's Bloch cell, 4–9 GHz at 20°, each span at
  most 7° of angle and reflect as Fresnel says at each frequency's angle
  within 0.012.

## The group job

`POST /api/jobs/split` takes a spec and the services:

```json
{ "spec": { "project": { … }, "setup": 0 },
  "services": ["http://127.0.0.1:8082", "http://lab:8082"] }
```

- The coordinating service is one of them if listed; else it runs no
  part itself.
- **Dividing**: the setup's excitations go to the services in turn,
  weighted by their workers, so four ports on two one-worker services make
  two parts of two. Never more parts than excitations.
- The group job's state is queued → running (progress: parts finished out
  of all, and each part's own progress) → finished, failed or cancelled.
  It holds its parts: `{ service, job, excitations, state }` each.
- **Failure**: a part that fails fails the group, with the part's
  message; the other parts are cancelled. Running a failed part again is
  a later step.
- **Cancel and delete** go to every part.
- **A service that goes away** mid-run: its part counts as failed once
  the service has not answered for a minute.

The coordinator follows each part with `GET /api/jobs/{id}` every second,
as `odezva-mcp`'s `jobs_wait` does, rather than holding event streams
open to its peers.

## Joining

Once every part has finished, the group job joins their results:

- **Per-run results** (`terminal` set: probes, port signals, per-run
  monitors) are listed as they are, each from its part. Small ones are
  copied; large ones are listed with where they are.
- **The S-matrix** takes each column from the part that ran it, and the
  rest of its fields (frequencies, impedances, reference phases, cutoffs)
  from the first part, after checking they agree.
- **Active S-parameters, Z, Y and renormalized S** follow from the joined
  S-matrix, as for any job.
- **Diagnostics per job** (the mesh) come from the first part; per-run
  ones from their parts.
- **Large** means over a limit (1 MB by default): field monitors and far
  fields mostly. Such an array is listed with a `location`:
  `{ "service": "http://lab:8082", "job": "…", "dataset": "…" }`.
  Clients read it there; the GUI already talks to every service.

A joined job's results are then those of one job, so Touchstone export,
resonances, combining runs and the GUI's views work on it unchanged.

## Services calling services

The coordinator calls the services a client named. A job service is a
tool on a trusted network, like the rest of Odezva, but it should not
call any address a request names:

- It calls only `http://` and `https://` addresses of job services, and
  checks each one's `GET /api/status` first.
- `--peer <address>` lists the services it may call; without it, it may
  call any the client names. A service open beyond a trusted network
  should list its peers.

## In the clients

- **GUI**: Run's menu gets **Split across services**, with a box per
  connected service (all ticked). The Jobs list shows a group job with
  its parts beneath, each with its service and progress. Results open as
  for any job.
- **MCP**: `run_setup` takes `split`, `true` for every job service or a
  list of their names. `jobs_wait` waits for the group job.
- **Scripts**: `POST /api/jobs/split` on any service.

## Phases

1. **Parts** (built 2026-12-20): `excitations` in a job spec, refused
   when it names an excitation the setup doesn't run; a test that two
   parts' S-matrix columns, renormalized together, equal the whole job's.
2. **Joining** (built 2026-12-20), in process: a group job whose parts
   all run on its own service, and the join, with large arrays left in
   place. Tested with the test solver and the 1D FDTD.

   As built: `POST /api/jobs/split { spec, parts? }`, one part per worker
   by default, so a service with several workers (or GPUs) runs one job's
   runs side by side. A thread per split job follows its parts every
   20 ms, needing no worker. `location` names only a job for now; phase 3
   adds the service. A part keeps the split job's large arrays, so it
   cannot be deleted alone.
3. **Remote parts** (built 2026-12-20): the HTTP client, `--peer`, the
   version check, following, cancelling and deleting parts, and
   `location` in results.

   As built: `services` takes addresses and `here`; a service is told
   from the others by a random `instance` in its status, new at each
   start. The solver must be equal in all it reports, version and
   settings included, not only present. Remote parts are polled every
   second; a 404 means the part is gone at once, other failures to
   answer count after a minute. A large array of a remote part is not
   copied at the join but at its first read through the split job, so
   clients read every array from the service they asked, and the GUI
   needs no change to show a split job's results. Only `http://`: TLS
   would need a client the workspace does not have.
4. **Clients** (built 2026-12-20): the GUI's split run and group jobs,
   and `run_setup`'s `split`.

   As built: the GUI splits over every connected service that runs the
   solver, the split job on the least busy, others called at the
   addresses the GUI knows; the Run menu shows when there are several
   services or one with several workers. `run_setup` keeps the split job
   on `service`, else the first service named, else the least busy.

## Open questions

- **Weighting by speed.** Dividing by workers ignores a GPU service that
  runs a part in a tenth of the time. Timing each service's last parts
  would do better; it waits until splitting is used.
- **Parts per excitation mode.** A waveguide port with several modes
  runs them one by one; splitting by mode needs a part to name terminals
  rather than excitations.
