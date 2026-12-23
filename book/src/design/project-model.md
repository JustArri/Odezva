# Odezva project model

Status: agreed design, implemented for 1D as "Current state" lists;
"Order" says what comes next.

## Goal

A project describes a **physical problem** completely enough that any
general-purpose electromagnetic solver can run it: time domain first, later
frequency domain, eigenmode and integral equation (MoM). Special-purpose
solvers read what they need from the same project and may add their own data
to a simulation setup.

The project never contains numerical method details. A mesh, a PML, update
coefficients or a time step belong to a solver, not to the project.

## Principles

1. **Physics, not numerics.** Materials are constitutive properties,
   boundaries are physical conditions, excitations and outputs are physical
   requests. A time-domain solver implements "open boundary" as a PML; the
   project only says "open".
2. **Geometry is mesh-independent.** The project has a domain of a fixed
   dimension (1D, 2D or 3D) and objects in it. Each solver meshes it its own
   way.
3. **Solver settings live in simulation setups.** A project holds any number
   of setups, each naming one solver by id with that solver's settings. A solver job is a snapshot of the
   project plus one setup, and runs on a worker (see "Jobs, workers and results").
4. **Solvers declare capabilities and settings.** Every solver the job
   service hosts reports what it supports and which settings it takes; the
   job service refuses a job its solver cannot run ("1D FDTD does not
   support …", "Decay level must be below 0"). The project itself never forbids a feature because some
   solver lacks it.
5. **Every number is an expression.** Any numeric field accepts an expression
   over parameters, so studies and sweeps can vary anything. Fields are
   constant by default; only material properties and signal waveforms may
   use the application variables `$t`, `$x`, `$y`, `$z`.
6. **Edits are cheap, the model is built on request.** Edits mark the project
   dirty; `model/update` evaluates everything and reports issues (see
   "Model").
7. **Agent- and script-friendly.** Every section is a typed API resource with
   atomic updates, machine-readable issues and events that carry the changed
   data.
8. **Two separate services.** Odezva is a *project editor* and a
   *solver/job service*, and neither depends on the other's state. The editor
   defines projects; the job service runs whatever it is sent: a `JobSpec`,
   a self-contained snapshot of a project and one of its setups. The GUI is
   one client of the editor; MCP servers and user scripts are others, and
   may also write project files or build a `JobSpec` themselves, so the
   project format and both APIs are public contracts.

## Services

```
        GUI (odezva-app), MCP, scripts
        ┌─────────────┴──────────────┐
        │ projects       JobSpec ──▶ │ jobs, results
        ▼                            ▼
┌─────────────────┐          ┌─────────────────┐
│ odezva-editor   │          │ odezva-runtime  │
│ projects, model │          │ queue, workers  │
│ files, issues   │          │ solvers, results│
└─────────────────┘          └─────────────────┘
        └──────── odezva-core ───────┘
```

Three binaries:

- **`odezva-editor`** (default port 8081), the project service: opens,
  edits, checks and saves projects; reports changes as events.
  `GET /api/projects/{id}/setups/{setup}/job-spec` answers the `JobSpec`
  for a setup (409 with the issues when it cannot run). It never talks to
  the job service.
- **`odezva-runtime`** (default port 8082), the job service: `POST /api/jobs`
  takes a `JobSpec` from any client, queues it, runs it on a worker with
  the solvers and keeps its state and results; reports jobs as events. It
  rebuilds and checks the model from the spec itself and trusts no client.
- **`odezva-app`** (default port 8080), the GUI: serves the web front end and
  `/config.json` with the two services' addresses (by default the same host
  on their ports). It has no project or job logic of its own.

Both services answer any origin (CORS), so the GUI, or a service, can live
elsewhere. `odezva-core` is the contract they share: the project format and
its validation, expressions, the model, `JobSpec`, jobs and results.

The GUI connects to each service separately. To run a setup it fetches the
spec from the editor and submits it to the runtime; it works out whether a
job is outdated by comparing the job's fingerprint with the project's. A
job keeps where it came from (project id when the spec carries one, project
and setup names, fingerprint) only as labels.

The GUI is one client. A later MCP service would be another, beside it: it
drives the editor to create and change projects and the runtime to run
them, for agents and user scripts alike. So both APIs are public contracts,
not GUI details.

## Current state

Implemented in `odezva-core`, `odezva-editor`, `odezva-runtime` and
`odezva-app`, as of 2026-12-15. The format is ready for 2D and 3D; only 1D
runs.

- Project: name, units (default mm, GHz, ns), frequencies of interest as
  constant expressions, revision, dirty and unsaved flags (the fingerprint
  differs from the one last saved or loaded). Saved files are versioned,
  stay at version 1 until the first release, and have a JSON Schema
  (`GET /api/project-schema`).
- Parameters: the expression `Engine`, with per-expression status and
  variable dependencies.
- Expression fields (`ExprField`) with allowed variables and value ranges,
  used by every section through the `FieldSet` trait.
- Materials: built-in Vacuum and PEC; normal materials with ε_r, μ_r, σ and
  σ_m that may vary in `$t` and space, and constant Debye, Lorentz and Drude
  terms; a preview color, optionally parametrized (see
  [Material colors](material-colors.md)).
- Domain: dimension, background material, padding and boundaries per face
  (`Faces`), electric, magnetic, open and periodic.
- Objects: `Box` shapes with a material, which can be disabled.
- Signals: built-in Gaussian, modulated Gaussian, Gaussian pulse, Ricker
  wavelet, tone burst, sine with ramps, and waveform expressions of `$t`,
  each with a band.
- Excitations: plane waves with direction and polarization angles, ports
  with TEM modes, each mode a terminal.
- Outputs: field probes, field monitors over a region, S-parameters and
  energy balances, recorded by one shared layer.
- Simulation setups (time and frequency domain) and solver capabilities.
- Every collection uses one `Collection<Id, T>` for stable ids, never
  reused, unique names and id order.
- Model: SI values of everything used, the domain's extent, issues and
  warnings with target, field and code, and the material map.
- Jobs: specs, a local worker pool, the test solver and the 1D FDTD,
  results as `.npy` datasets on rectilinear grids, solver diagnostics.
- API: every section, the model and its map, saved projects, jobs, results
  and events; every error is JSON with a code. `--openapi <file>` on either
  service writes its OpenAPI document for the front end's orval clients.

## Project structure

```
Project
├── name, description
├── version                       saved-file version, for migrations
├── units                         display units for expressions
├── frequencies_of_interest       band of interest (expressions)
├── parameters                    the expression Engine
├── materials                     library: id → Material
├── domain                        dimension, background material, padding, boundaries
├── geometry                      id → Object (shape + material)
├── signals                       library: id → Signal (waveforms)
├── excitations                   id → Excitation (plane wave, port, …)
├── outputs                       id → Output (probe, field monitor, …)
└── setups                        id → SimulationSetup (one solver each)
```

Every collection uses stable ids, and names are unique within a
collection. The API addresses entities by id; names exist for people,
agents and error messages.

A deleted entity's id is never given to another: clients, undo histories
and stored results may still hold it, and would take the new entity for
the old one. Each collection counts its ids upward, and the project file
keeps the counters in `next_ids` (a counter left out is 0), so that this
holds after the project is reopened. A counter behind the file's ids is
raised to just past them.

## Expression fields

All numeric inputs are expression fields (`ExprField`). Each section
describes its fields once, as a type generic over the field (`Shape<F>`,
`MaterialKind<F>`), and the `FieldSet` trait handles them for every section:

- The owning entity holds the field's `ExpressionId`; the Engine holds the
  source.
- Creating, updating and deleting the entity creates, updates and deletes its
  expressions, so nothing leaks.
- Each field has a **quantity** (length, frequency, time, dimensionless,
  conductivity, …), a set of **allowed variables** and a **value range**
  that the model checks.
- The same type serves requests (`String` sources), saved projects
  (`ExprField`), clients (`ExprInfo`) and the model (`ExpressionValue` in
  SI).
- The API takes a field as a source string and returns
  `{ "expression": "2*w", "value": ExpressionValue }`.

Loading a project collects every owned `ExpressionId` from all sections and
checks that each exists and has exactly one owner. This generalizes today's
geometry check.

### Constant fields

**Fields are constant by default.** A field may use `$t`, `$x`, `$y` or `$z`
only where the physics needs it, and only the variables listed:

| Field | Allowed variables |
|---|---|
| Material properties (ε_r, μ_r, σ, σ_m) | `$t`, `$x`, `$y`, `$z` |
| Material colors (see [Material colors](material-colors.md)) | `$t`, `$x`, `$y`, `$z` |
| Signal waveform | `$t` |
| Everything else | none |

"Everything else" includes the frequencies of interest, units-dependent sizes,
geometry, padding, dispersion parameters, excitation and port settings,
output positions, frequencies and times, and setup settings. A time- or
space-dependent band of interest, for example, has no meaning.

A field can break this rule directly (`end = 2 + $t`) or through a parameter
(`end = w` after `w` is edited to `1 + $x`). The second case appears without
the field being touched, so the rule cannot be checked only when the field is
edited. It is enforced in three places:

1. **Field status.** Every field's API value is evaluated right after any
   edit, as parameters are today. A field that depends on a variable it may
   not use reports
   `{ "kind": "error", "error": "variable_not_allowed", … }` instead of
   `varying`, so clients see the problem immediately, wherever it came from.
2. **Edits to the field itself.** Setting a constant field to an expression
   that uses a variable directly is rejected with `400`, since that edit can
   never be valid. Edits that make it depend on a variable through a parameter
   are accepted and reported as in point 1, because rejecting a parameter edit
   for its effect on some unrelated field would be surprising.
3. **Model check.** Every field that breaks the rule is an issue with code
   `variable_not_allowed`, so a project in that state cannot be run.

## Units

```
Units { length: LengthUnit, frequency: FrequencyUnit, time: TimeUnit }
```

- Length: m, cm, mm, µm, nm. Frequency: Hz, kHz, MHz, GHz, THz. Time: s, ms,
  µs, ns, ps, fs.
- Expressions are written in project units (`w = 2` means 2 mm when length is
  mm), and so are `$x`, `$y`, `$z` and `$t`. The model converts to SI; solvers
  only ever see SI.
- Changing a unit does not rescale stored numbers: it changes what they mean,
  as in CST. The API documents this; a separate "rescale" action can come
  later.
- Conductivity is always S/m and permittivity and permeability are relative,
  so they need no unit choice.

Defaults: mm, GHz, ns.

## Materials

```
Material { name, color, kind: MaterialKind }

MaterialKind
├── Pec                       perfect electric conductor
└── Normal                    isotropic, linear
    ├── epsilon_r: expr       relative permittivity (ε∞ when dispersive)
    ├── mu_r: expr            relative permeability (μ∞ when dispersive)
    ├── sigma: expr           electric conductivity, S/m
    ├── sigma_m: expr         magnetic conductivity, Ω/m
    ├── electric_dispersion: Vec<DispersionTerm>
    └── magnetic_dispersion: Vec<DispersionTerm>

DispersionTerm
├── Debye   { delta, relaxation_time }
├── Lorentz { delta, resonance_frequency, damping }
└── Drude   { plasma_frequency, collision_frequency }
```

- Property expressions may use `$t` and `$x/$y/$z`: this is how time- and
  space-varying materials are defined. Dispersion terms must be constant (see
  "Constant fields").
- Every project starts with two built-in materials: **Vacuum** (id 0, the
  default background) and **PEC** (id 1). They can be renamed and recolored
  but not deleted or otherwise changed.
- Value ranges, checked by the model on constant values: `epsilon_r` and
  `mu_r` positive, `sigma` and `sigma_m` not negative; relaxation times and
  resonance and plasma frequencies positive, damping and collision
  frequencies not negative. Dispersion frequencies are ordinary frequencies
  (Hz in SI), not angular ones.
- The model includes, and checks, only the materials something uses, so a
  half-finished material in the library does not block a run.
- A material patch with a new `kind` that has the same fields updates the
  expressions in place; a kind with other fields (another dispersion term,
  PEC) replaces them.
- Deleting a material that an object or the domain uses is rejected (409)
  and the error lists the users. The domain joins this check in step 4.
- Later kinds fit the same enum, such as tabulated dispersion data. Lossy
  metal is one already; anisotropy and nonlinearity are optional parts of
  a normal material. Diagonal anisotropy is an optional
  part of a normal material instead, since it changes no other property.

## Domain and boundaries

```
Domain {
    dimension: Dimension,            fixed when the project is created
    background: MaterialId,
    padding: per face, length expr,  space added around the objects
    boundaries: per face, Boundary,
}

Dimension: One | Two | Three
Boundary: Electric | Magnetic | Open | Periodic | Symmetry
```

- The computational domain is the objects' bounding box plus padding.
- **1D** uses the z axis. Objects are intervals along z, and the domain has
  two faces, z-min and z-max. Fields are transverse (Eₓ, Hᵧ or Eᵧ, Hₓ).
- **2D** and **3D** add faces. Periodic boundaries pair opposite faces;
  symmetry planes say whether the tangential E or H field vanishes.
- The dimension is fixed at creation because changing it would invalidate the
  geometry.

Implemented so far:

- Only `Dimension::One` exists; `Two` and `Three` arrive with 2D/3D shapes,
  together with their extra faces. `Dimension::axes()` lists the axes, and
  the `extent` is a `Bounds` box. Per-face values are `Faces<T>` with
  `z_min` and `z_max`.
- Boundaries are `electric`, `magnetic`, `open` and `periodic`. `Symmetry`
  comes with 2D/3D: in 1D a symmetry plane is the same as an electric or
  magnetic wall.
- New projects get the Vacuum background, zero padding and open boundaries.
- Padding is constant and not negative. The model computes the domain's
  `extent` (in meters) when every object and padding value is known.
- Model issues: `empty_domain` when there are no objects, and
  `boundary_mismatch` when only one of two opposite faces is periodic.
- The background material counts as used: it is in the model's materials,
  and deleting it is rejected.

## Objects

```
Object { name, material: MaterialId, shape: Shape }

Shape
├── Box { min: Point, max: Point }    1D: an interval along z
├── (later 2D) Polygon, Circle
└── (later 3D) Cylinder, Sphere, Extrusion, Boolean, Imported
```

- A shape must match the domain dimension; a mismatch is a model issue.
- Overlapping objects are a model issue, as today. Boolean shapes will be the
  way to combine objects in 2D/3D. *Superseded on 2026-12-16: overlaps
  resolve by the geometry list's order in every dimension (see [2D projects](project-2d.md)).*
- Layers became `Interval` objects with a material, now `Box` objects
  (see "Dimensions"); the API's `layers` are now objects, listed as `geometry`.
- `enabled` (default true): a disabled object is kept but left out of the
  model.
- An object must refer to an existing material; unknown materials are
  rejected (400) and checked again on load.

## Signals

A signal is a waveform that excitations refer to. Signals are a library, so
several excitations can share one.

```
Signal { name, kind: SignalKind }

SignalKind
├── Gaussian                    derived from the frequencies of interest
├── ModulatedGaussian { center, bandwidth }
├── GaussianPulse { max_frequency }
├── Ricker { peak }
├── ToneBurst { frequency, cycles }
├── Sine { frequency, ramp, duration }
└── Expression { waveform: expr of $t, duration }
```

- Every project has a built-in default Gaussian signal.
- Frequency-domain solvers use only the band (frequencies of interest or the
  Gaussian's band). Time-domain solvers use the waveform.

Implemented:

- The built-in signal is a `gaussian` named "Gaussian" (id 0). Its band is
  the project's frequencies of interest. It can be renamed, but not deleted or changed
  in kind.
- `modulated_gaussian { center, bandwidth }`: constant, positive
  frequencies; the band is `center ± bandwidth / 2`, so the model reports a
  bandwidth over twice the center as `out_of_range`.
- `gaussian_pulse`, `ricker`, `tone_burst` and `sine`: constant, positive
  parameters. Their bands (−20 dB of the spectrum; a sine's is
  `frequency ± 1/ramp`) come from one function shared by the model and the
  waveforms. A sine whose two ramps are longer than its duration is
  `out_of_range` on `ramp`.
- `expression { waveform, duration }`: the waveform may use `$t` only; the
  duration is a constant, positive time. Its band is not analyzed (`None`).
- Signals are unit-free; excitations scale them.
- The model includes and checks only the signals excitations use, with their
  band in Hz.
- Deleting a signal an excitation uses is rejected (409) and lists the users.
- `GET /api/projects/{id}/signals/{signal_id}/preview?points=` samples a signal
  as solvers run it (`odezva_core::waveform`, shared with the 1D FDTD) from
  the current definition, without building the model: the waveform over its
  duration in project time units, and its spectrum's magnitude in dB from
  0 Hz past its band, in project frequency units. A signal or frequency
  range without a constant value answers 422 with the reason.

## Excitations

```
Excitation { name, signal: SignalId, kind: ExcitationKind }

ExcitationKind
├── PlaneWave { direction, polarization, amplitude }
└── Port      { face, reference_impedance, modes }
```

- **Plane wave:** direction and polarization are angles (see
  "Dimensions"); in 1D the direction is +z or −z.
- **Port:** a port sits on a domain face; in 1D, z-min or z-max with the
  plane-wave (TEM) mode. Ports define S-parameters: every project with ports
  can request them.
- Later: discrete (lumped) ports, current sources, field imports.

Implemented:

- `plane_wave { direction: { theta, phi }, polarization: { angle },
  amplitude }`, angles in degrees (radians in the model, `Quantity::Angle`);
  E = cos ψ θ̂ + sin ψ φ̂ (`plane_wave_vectors`). In 1D θ is 0 or 180,
  otherwise `dimension_mismatch`. The amplitude is the peak E in V/m.
- `port { face: z_min | z_max, modes: [tem { polarization: { angle } }],
  reference_impedance? }`, at least one mode (400 otherwise). Each mode is a
  terminal `{ excitation, mode }`: one run, one row and column of the
  S-matrix. A 1D TEM mode's E points at its angle from +x towards +y.
  S-parameters are referred to `reference_impedance` (Ω, positive); absent
  means the port's own line impedance, in 1D the wave impedance of the
  medium at the face (377 Ω in vacuum), so an empty line is a plain delay.
- An excitation without `signal` uses the built-in Gaussian; an unknown
  signal is rejected (400) and checked again on load.
- Model issues: a port on a face whose boundary is not `open`
  (`boundary_mismatch`), modes on one face that are not perpendicular,
  within a port or across ports (`port_conflict`), and a
  plane wave entering through a face that is not `open` (`boundary_mismatch`:
  a wave cannot come from behind a wall, and periodic domains have no
  outside).

## Outputs

Outputs are physical results a solver should produce.

```
Output { name, kind: OutputKind }

OutputKind
├── FieldProbe   { field: E | H, component, position }
├── FieldMonitor { field: E | H | PowerFlow | CurrentDensity, at: FrequencyPoint | TimeSamples }
├── SParameters  { ports: all | list }
└── FarField     { frequency, region?, step? }
```

- A probe records a field at one point; a time-domain solver gives a time
  signal, a frequency-domain solver values at its frequencies.
- A monitor records a field over the domain, or a region of it, at given
  frequencies or times.
- A far field transforms a closed surface's fields to a pattern over
  directions ([design](far-fields.md)).
- Later: energy, voltage and current integrals.

Implemented:

- `field_probe { field: e | h, component: x | y | z, position }`; the
  position is a `Point` of constant lengths, `{ z }` in 1D. A `z` component in 1D is a
  `dimension_mismatch` issue (1D fields are transverse), and a position
  outside the domain extent is `outside_domain`.
- `field_monitor { field: e | h | power_flow | current_density | electric_energy_density | magnetic_energy_density | power_loss_density, at }` with
  `at` either `frequency { frequency }` or `times { start, end?, step }`
  (no end: until the run stops); all constant. A monitor ending before it starts is `invalid_interval`.
  `region { min, max }` is optional (absent: the whole domain); a region
  ending before it starts along an axis is `invalid_interval`, one not
  inside the extent `outside_domain`.
- `s_parameters { ports }`: a list of excitation ids, or absent for every
  port. Listed excitations must exist (400) and cannot be deleted while
  listed (409). In the model, `ports` is always the resolved list; a listed
  excitation that is not a port, or no ports at all, is
  `invalid_reference`.

## Simulation setups

```
SimulationSetup { name, setup: SolverSetup }

SolverSetup {
    solver: String,                          a solver id, such as fdtd_1d
    settings: key → expression | { choice },  absent keys take the default
    excitations: all | list,
}
```

- Setups are saved in the project, so a study is reproducible.
- A project can hold several setups, for example a coarse and a fine run,
  or two solvers for comparison.
- The project format knows no solver: which settings exist, their meaning,
  quantity, default and range are the solver's (`SettingSpec`, below). A
  number setting is a constant expression in the project's units (the model
  keeps it in project units, as only the solver knows its quantity; the
  model carries `units` for the conversion); a choice is `{ "choice": … }`.
- The editor checks only what needs no solver: the solver id and keys are
  identifiers (400 otherwise), numbers are constant expressions, and the
  excitation list. Unknown fields in a setup are rejected, so a project file
  in an older setup format fails to load with a message naming the field.
- A setup that does not excite every port of an S-parameter output has an
  `invalid_reference` issue on `excitations`: column *j* of an S-matrix
  needs port *j* excited.
- `excitations` lists the excitations a run uses, or is absent for all of
  them. Listed excitations must exist (400) and cannot be deleted while
  listed (409). In the model the list is always resolved; an empty one is
  `invalid_reference`.

## Solvers: capabilities and settings

Each hosted solver reports a `SolverInfo { id, name, version, description,
capabilities, settings }`; the runtime lists them at `GET /api/solvers`.

```
Capabilities {
    dimensions, time_varying_materials, space_varying_materials,
    dispersion, boundaries, excitations, signals, outputs,
}

SettingSpec { key, label, description, group?, when?: { key, values }, kind }
SettingKind
├── Number  { quantity, unit?, default, min?, max? }   SI; limits { value, inclusive }
├── Integer { default, min?, max? }
└── Choice  { options: [{ value, label }], default }
```

The job service checks every submitted job against the solver its setup
names (`check_supported`): `Model::unsupported` for capabilities, and
`setting::resolve` for settings: unknown keys or a value of the wrong kind
(`invalid_setting`), a value outside its range (`out_of_range`), no constant
value (`unevaluable`). Settings whose `when` does not hold are ignored, missing
ones take their default. It refuses with 409 and the issues; a worker checks
again before running and hands the solver the resolved `Settings` in SI.
`POST /api/jobs/check` answers the same issues without queueing, so the GUI
can show them while a setup is edited. The GUI builds the setup form from
the settings, shows the solvers and their settings on its Solvers page, and
says in each setup which solver runs it, or that none does.

Later, meshers could be described the same way: a solver or a setup would
pick one, the runtime would list them with their capabilities and settings,
and the GUI could ask a job for its resulting mesh.

Each setup gets a `setup_issues` entry with its own field issues (settings
without a constant value, the excitation list). A setup can run when the
model has no `issues` and its entry is empty, and its solver accepts it.

## Model

`model/update` evaluates the whole project and returns:

- units, domain extent and boundaries in SI,
- every object with evaluated shape, material and color,
- every material with evaluated constant properties, or which variables it
  varies with,
- excitations, signals and outputs with evaluated values,
- `issues`: general problems,
- `setup_issues`: problems per setup,
- `warnings`: what runs but may mislead, such as a signal whose band does
  not cover the frequencies of interest (`band_not_covered`). They never block a
  run, and use the same `ModelIssue` shape.

An issue is machine-readable:

```
ModelIssue {
    target: Object(id) | Material(id) | Domain | Excitation(id) | Output(id) | Signal(id) | Setup(id),
    field: Option<String>,        "start", "epsilon_r", …
    code: IssueCode,              varying_not_allowed, overlap, unevaluable, …
    message: String,
}
```

The GUI renders the model; agents read `issues` to fix a project before
running it.

## Jobs, workers and results

Status: implemented (steps 8–10): the shared types in `odezva-core/src/jobs`,
the solver interface, recording and process protocol in `odezva-solver`,
the store, worker pool and endpoints in `odezva-runtime`, and the 1D
solvers in `odezva-solvers-1d` (see "1D time-domain solver"), each a
program the job service runs per job ([solver programs](solver-binaries.md)).
A setup naming a solver the service does not host answers 501.

### Jobs

A job runs one setup of one project. It is created from the project as it is
when submitted, and does not change when the project changes afterwards.

```
JobSpec {                        what a worker needs, nothing else
    project: ProjectDefinition,  the saved form, version 1
    setup: SetupId,
    project_id: Option<ProjectId>, the editor's id, a label only
}

Job {
    id: JobId,                   UUID, unique across projects
    project: Option<ProjectId>, project_name,
    setup: SetupId, setup_name, solver: String,   the solver id
    fingerprint,                 the project's fingerprint at submission
    submitted_at,
    state: JobState,
}

JobState
├── Queued
├── Running   { started_at, progress: Progress }
├── Finished  { started_at, finished_at }
├── Failed    { finished_at, error }
└── Cancelled { finished_at }

Progress {
    phase: preparing | meshing | solving | post_processing,
    fraction: Option<f64>,      0..1 when the solver can estimate it
    excitation: Option<ExcitationId>,
    message: String,            "t = 1.2 ns, energy −23 dB", …
}
```

- `JobSpec` uses the saved form because it is self-contained, versioned and
  validated on load. It serializes to JSON, so the same spec runs on a local
  or remote worker.
- The editor's `job-spec` builds the model from the current definition, not
  from the last `model/update`; the dirty flag does not matter. It is
  rejected (409, with the issues in the body) unless `can_run(setup)` holds.
  The runtime checks a submitted spec the same way, whoever made it, so a
  queued job never fails on a problem the model check could have found.
- A job keeps its spec, so it can be rerun exactly, and its results stay
  meaningful after the project changes. A job is `outdated` while the
  project's `fingerprint` differs from the job's: a stable hash of the saved
  form (64-bit FNV-1a over its JSON). Unlike the revision, which restarts
  when a project opens, it can be stored. Clients compare it with the open
  project's; the runtime knows no open projects.

### Workers

A worker runs a `JobSpec` and reports what happens as a stream of events:

```
WorkerEvent
├── Started
├── Progress(Progress)
├── Finished(Results)
└── Failed(error)
```

The worker side lives in `odezva-core` only, without the HTTP server:

1. Load the snapshot (`ProjectDefinition` with its validation).
2. Build the model and check `can_run(setup)` again, and the setup against
   the solver's capabilities and settings.
3. Hand the snapshot, its model, the setup and its resolved settings to the
   solver the setup names. The solver compiles an `ExpressionRuntime` for the varying
   expressions it needs (`SolverInput::runtime`), because the runtime samples
   them at the solver's own points, known only after meshing:

```
trait Solver {
    fn info(&self) -> SolverInfo;     // id, capabilities, settings
    fn run(&self, input: &SolverInput, context: &mut RunContext) -> Result<Results<Array>, SolverError>;
}
```

`RunContext` reports progress and says whether the job was cancelled; a
solver calls `context.check()?` at least once per time step or frequency
point. `run_job(spec, solver, context)` does steps 1–3.

`TestSolver` (`jobs::test_solver`) has no physics: it writes results of the
right shapes and units (a Gaussian pulse at probes, zeros elsewhere), reports
progress and can be slowed down, for testing everything around solvers. It
exists only in tests: other crates' tests get it with `odezva-solver`'s
`testing` feature, and no job service hosts it.

The app runs a local worker pool: a queue by priority, one job at a time by
default (`--workers`; solvers parallelize internally), on worker threads; a
job starts only when its cores, GPU and memory are free
([The queue](../jobs.md#the-queue)). Queued and
running jobs are kept in memory with their progress and saved on every state
change, not on every progress report. The `queued` event is sent before a
worker can start the job, so events always arrive in state order. Cancelling a
queued job removes it; cancelling a running one sets its flag, and the job
ends as `Cancelled` with no results. Stopping the app fails queued and running
jobs as interrupted; a crash leaves them for the next start to fail. Every
job runs in a process of its solver's program
([solver programs](solver-binaries.md)), on this machine or another, which
receives the `JobSpec` on stdin and sends back the events as JSON lines.

### Excitations in a run

Each terminal a setup selects (each plane wave, each mode of each port) is
solved on its own, as CST does by default. Results are kept per terminal,
so a probe in a run with two single-mode ports has two time signals.
S-parameters need this: column *j* of the S-matrix comes from exciting
terminal *j* alone. Solving selected excitations together
(superposition) can come later as a setup option.

### Results

Results are physical and solver-agnostic: what an output asked for, in SI
units, whatever produced it.

```
Results {
    job: JobId,
    outputs: Vec<OutputResult>,
}

OutputResult { output: OutputId, name, data: OutputData }

OutputData
├── FieldProbe   { per terminal: TimeSignal | Spectrum }
├── FieldMonitor { per terminal: FieldSnapshot | FieldSeries }
└── SParameters  { terminals: [Terminal], reference_impedances, frequencies,
                   values: [port i][port j][frequency] complex }

TimeSignal    { start, step, values,                 real, sampled evenly
                spectrum?: Spectrum }
Spectrum      { frequencies, values }                 complex
FieldSnapshot { frequency, grid, x, y, z }           complex phasors
FieldSeries   { times, grid, x, y, z }               real, [times, …grid]
```

- A time-domain solver gives probes a `TimeSignal` with its spectrum
  (datasets `e0m0.values`, `e0m0.frequencies`, `e0m0.spectrum`) and frequency
  monitors a `FieldSnapshot` (a running DFT); a frequency-domain solver
  gives probes a `Spectrum`. Spectra, like monitor phasors and
  S-parameters, are divided by the excitation signal's spectrum, so they
  mean the same whichever solver made them.
- S-parameters are always over the frequencies of the project's frequency
  range (a solver setting, such as `frequency_points`); a time-domain solver
  gets them from DFTs of the port signals. They are referred to each
  port's `reference_impedance` with power waves.
- Positions are the solver's sample points (cell centers in FDTD), in
  meters. Results never expose the mesh otherwise.
- The result types are generic over the array: `Results<Array>` holds the
  data (shape, SI unit, `real` or `complex` values); `Results<ArrayRef>` is
  the stored index, naming each array's dataset with its shape, unit and
  dtype. Datasets are named by array, prefixed with the excitation:
  `e0m0.values` (excitation 0, mode 0), or `values` for S-parameters.

### Storage

Jobs and results are kept on disk, next to the projects:

```
<data dir>/jobs/<job id>/
├── job.json        Job, with its state
├── spec.json       JobSpec
├── results.json    the Results index: every dataset with its shape and file
└── data/<output id>/<dataset>.npy
```

- Arrays are NumPy `.npy` files (format 1.0, byte-for-byte what
  `numpy.save` writes): scripts read them with `numpy.load` and Rust writes
  them without a NumPy dependency. Complex values are `complex128`.
- JSON files are written through a temporary file and renamed, so a crash
  never leaves half a file. Datasets are looked up in the index, never
  used as paths unchecked.
- Small arrays could be returned inline, but the format is the same for
  every size.
- When the runtime starts, any job left `Queued` or `Running` becomes `Failed`
  with "interrupted"; it can be rerun.
- Results stay until their job is deleted. Closing or deleting a project
  leaves its jobs.

### API

On the editor:

| Resource | Methods |
|---|---|
| `/projects/{id}/setups/{setup_id}/job-spec` | GET: the spec, or 409 with `{ message, issues }` |

On the runtime:

| Resource | Methods |
|---|---|
| `/jobs` | POST a spec: 201 with the job, 409 with `{ message, issues }`, 422 for an invalid spec or a missing setup, or 501 when no solver of the kind is available. GET: every job, newest first; `?project=<id>` for one project's |
| `/jobs/{job_id}` | GET, DELETE (deletes its results; a running job must be cancelled first) |
| `/jobs/{job_id}/cancel` | POST: a queued job ends at once; a running one is returned running and ends at the solver's next check. 409 once ended |
| `/jobs/{job_id}/rerun` | POST: a new job from the same spec |
| `/jobs/{job_id}/results` | GET: the results index with dataset URLs |
| `/jobs/{job_id}/results/{output_id}/{dataset}` | GET: JSON by default, `.npy` with `Accept: application/x-npy`; `start` and `count` for some frames along the first axis |
| `/jobs/{job_id}/results/{output_id}/extent` | GET: the ranges of the `datasets` named, with their 99th percentiles, and their largest magnitude as a vector, with its 99th percentile |

Runtime events: `Job` with the full job whenever its state changes, and
`JobProgress { job_id, progress }` at most every 250 ms per job (phase
changes always), and `JobDeleted { job_id }`. The editor's project
summaries and every `ProjectChange` carry the project's `fingerprint`, so a client can tell
which jobs are outdated as edits arrive, without refetching jobs. Store work runs off the async runtime
(`spawn_blocking`).

### Decisions

Agreed on 2026-12-14:

1. Each selected excitation is solved on its own; solving them together
   can come later as a setup option.
2. Arrays are `.npy` files.
3. A job is outdated when the project differs from its snapshot, compared
   by fingerprint. (Agreed as the revision first; revisions restart when a
   project opens, so they cannot be stored.)
4. One job runs at a time by default, configurable.

## 1D time-domain solver

`odezva-solvers-1d/src/fdtd_1d` (`fdtd_1d`, "1D FDTD"). FDTD on a
non-uniform Yee grid along z. Settings: `cells_per_wavelength`,
`min_cell_size` (Mesh), `stop` (`energy_decay` with `level_db`, or
`duration` with `duration`), `frequency_points` (Results).

- **Fields:** an x-polarized run has Eₓ and Hᵧ, a y-polarized one Eᵧ and Hₓ.
  E sits on nodes at whole time steps, H on cells half a step later.
- **Mesh:** breakpoints at the extent's ends and the object edges, so
  material interfaces fall on nodes; breakpoints closer than
  `min_cell_size` merge. Each segment gets uniform cells no longer than its
  material's shortest wavelength (largest index) at the highest frequency (the project's, or a used
  signal's band end if higher), divided by `cells_per_wavelength`. Nodes on
  an interface average ε and σ of the cells beside them.
- **Time step:** 0.95 of the stability limit, from the largest Gershgorin
  row sum of the update operator plus the squared natural frequencies of
  dispersion; on a uniform grid that is the Courant
  limit h/c, and on a non-uniform one each region runs near its own limit.
- **Boundaries:** `open` adds 20 cells of graded (cubic) matched PML,
  backed by an electric wall; `electric` holds E = 0 at the face; `magnetic`
  holds H = 0 there; `periodic` wraps the grid around.
- **Materials:** constant or varying ε_r, μ_r, σ, σ_m, Debye, Lorentz and
  Drude dispersion (electric and magnetic), and PEC (E = 0 on its nodes).
  Points in constant, non-dispersive materials use the classic update with
  fixed coefficients; the others use the general update, which advances D
  (B) and recovers E (H) from it, so the flux stays continuous when ε (μ)
  changes in time. Conductivity is centered in time; Debye terms use the
  trapezoid rule, Lorentz and Drude ones a central difference. Varying
  properties are evaluated at each node (ε, σ) and cell center (μ, σ_m),
  every step if they depend on `$t`: ε and σ_m at whole steps, μ and σ at
  half steps. An interface node averages its two cells.
- **Sampling before the run:** each material is sampled over the space it
  fills (33 points per region) and, if time-varying, over the run (201
  times: the duration, or for energy decay twice the longest signal plus
  50 vacuum transits). Values outside the allowed ranges (ε_r, μ_r
  positive, σ, σ_m not negative) fail the job, naming material, place and
  time. The smallest ε and μ set the time step, the largest index (also
  over the band, with dispersion) sets the cell size. If during the run ε
  or μ falls below 0.95² of its sampled minimum, the run fails rather than
  go unstable.
- **Open faces** need a constant, non-dispersive material at the face (the
  PML and the TFSF source assume one); otherwise the job fails and asks for
  padding of another material.
- **Sources:** each excitation is solved on its own. Plane waves and ports
  enter through a total-field/scattered-field plane at their face; behind
  it is the PML. A port launches an x-polarized wave of 1 √(W/m²) at the
  signal's peak (E = √η·s(t)).
- **Signals:** a Gaussian signal is `exp(-((t−t₀)/τ)²) cos(2πf_c(t−t₀))`
  whose spectrum falls to −20 dB (amplitude) at the band edges and which
  starts at −120 dB; the built-in one covers the frequencies of interest, a
  modulated one `center ± bandwidth/2`. Expression signals are evaluated
  with `$t` in project time units, zero after `duration`.
- **Outputs:** probes record every step (H probes start at dt/2).
  Frequency monitors run a DFT of the fields and of the signal and divide:
  the phasor is the steady-state field for the signal replaced by
  `cos(2πft)`, amplitude kept, with x(t) = Re(X e^{jωt}). Power flow is
  ½ E × H* (z component), current density σE (its transform is taken of
  σE itself, so a time-varying σ counts). Time monitors take a
  snapshot every n steps from the first at or after their start, with H
  half a step earlier. Monitors cover the extent's nodes; H is interpolated to them.
  Probes keep a DFT of their samples over the setup's frequency points
  (phasors advanced by rotation, so a step costs one complex product per
  frequency), divided by the signal's DFT at E's steps.
- **S-parameters:** each port's outgoing wave is the total E at its face
  node, less the incident E (√η times the signal) at the excited port; a
  port of the other polarization than the excited one receives nothing.
  With power waves a = E_inc/√η, b = E_out/√η, column *j* is b_i/a_j from
  port *j*'s run, referred to the faces as reference planes and to each
  port's medium η. It is then renormalized to the reference impedances,
  S' = C (S − Γ)(I − ΓS)⁻¹ C⁻¹ with Γᵢ = (Rᵢ − ηᵢ)/(Rᵢ + ηᵢ) and
  Cᵢ = (ηᵢ + Rᵢ)/(2√(ηᵢRᵢ)). The 1D line is a unit-aspect TEM line, so its
  impedance is η, and a port without a reference impedance is referred to
  it (the result's `reference_impedances` lists the values used). With a
  50 Ω reference, an empty vacuum line is a 377 Ω line between 50 Ω
  references and reflects.
- **Stop:** `duration` runs to that time. `energy_decay` checks the
  energy in the extent every 16 steps and stops once the signal has ended
  and the energy is `level_db` below its peak; it gives up (with a warning
  in the log) at 100 × (signal + one transit of the domain), and no run
  exceeds 20 million steps.
- **Validation** (tests): a pulse crosses vacuum unchanged in both
  directions and polarizations; the PML reflects less than 10⁻⁴; electric
  and magnetic walls give standing waves with reflection −1 and +1; slabs
  (lossless, lossy, magnetic, and with both conductivities) match the
  analytic Fabry–Pérot field within 1 % at 3, 5 and 8 GHz, and so do
  Debye, Lorentz, Drude and magnetic Lorentz slabs and a lossy magnetic
  slab run through the general update; a slab whose ε_r rises linearly in
  z matches a transfer-matrix solution; a pulse in a medium whose ε_r
  jumps from 1 to 4 splits into 0.375 forward and −0.125 backward, as D
  and B continuity say; power flow and port power match their definitions;
  probe spectra in vacuum are e^{-jkz} (and e^{-jkz}/η₀ for H) over the
  whole band; an empty line between ports has the S-parameters of a
  transmission line between its reference impedances (η₀ and 50 Ω), and a
  slab between ports all four analytic S-parameters within 1 % up to
  8 GHz.

## Saved files

A project file is the serialized `ProjectDefinition`, versioned with the
`Migrations` derive from `odezva-migrations-derive` (copied from aaw, with a
`schema = false` option for crates without utoipa):

- Every file has a `version` field. Loading reads it first, deserializes the
  matching layout and migrates step by step to the current one.
- The whole file has one version, at its root. Nested types are not
  versioned separately.
- To change the format: bump `version`, freeze the previous layout as
  `ProjectDefinitionV{n}` (copying any nested types whose layout changes) and
  implement `From<ProjectDefinitionV{n}> for ProjectDefinitionV{n + 1}`.
  Migrations are written by hand; nothing is inferred.
- A file with an unknown or missing version is rejected.
- After migration, the definition is validated (settings, ids, expression
  ownership, references between sections) and rejected with an error if it is
  broken, never loaded half-broken.

Until the first release, every stored format stays at version 1 and changes
in place, without migrations; files saved by an older development build may
fail to load. Migrations start with the first change after the release.

## API

Each section follows the pattern parameters, materials and objects use:

| Resource | Methods |
|---|---|
| `/projects/{id}/units` | GET, PUT |
| `/projects/{id}/units/rescale` | POST |
| `/projects/{id}/frequencies-of-interest` | PUT |
| `/projects/{id}/materials`, `/{material_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/domain` | GET, PATCH |
| `/projects/{id}/geometry`, `/{node_id}` | GET, POST, PUT / GET, PATCH, DELETE |
| `/projects/{id}/signals`, `/{signal_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/excitations`, `/{excitation_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/outputs`, `/{output_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/setups`, `/{setup_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/model`, `/model/update` | GET / POST |

- PATCH is atomic: if any field is rejected, nothing changes.
- Each section has an event, `{ updated: [...], deleted: [ids] }`, carrying
  the full new entities.
- `GET /api/projects/{id}` returns every section, so a client can load a project
  in one request.

## Dimensions: one format for 1D, 2D and 3D

Status: agreed and implemented (2026-12-15). Only 1D runs, but
parts of the format assume it: bare numbers for positions, intervals, two
faces, ±z plane waves, ports with a polarization, and results on a list of z
positions. Formats stay at version 1 with no migrations until the first
release, so this is the time to change them. The aim is that **1D is the
special case of 3D, not a separate model**: adding 2D and 3D then adds
values (shape types, faces, axes), not new shapes of the format, and every
1D project keeps its meaning.

### Axes

| Dimension | Axes | Invariant along | Faces |
|---|---|---|---|
| `one` | z | x, y | `z_min`, `z_max` |
| `two` | x, z | y | adds `x_min`, `x_max` |
| `three` | x, y, z | — | adds `y_min`, `y_max` |

2D is the x–z plane, not x–y, so that each dimension only adds an axis: z
stays the axis 1D stacks layers and propagates along, and a 1D project
reads as a 2D one that is invariant in x. The **active axes** of a project
are those of its dimension; everything below is written in them.

- A request or a saved file that gives a coordinate, face or axis the
  dimension does not have, or leaves one out, is rejected (400; on load, an
  unreadable file), as an unknown material is.
- An expression that uses the variable of an axis the project does not have
  (`$x` in 1D) is a `dimension_mismatch` issue: the fields do not vary along
  it.

### Points and shapes

```
Point { x?, y?, z? }                     length expressions, active axes only

Shape
├── Box { min: Point, max: Point }       1D: an interval; 2D: a rectangle
├── (2D) Polygon, Circle, …
└── (3D) Cylinder, Sphere, Extrusion, Boolean, Imported, …
```

- `Box` replaces `Interval`: `{ "type": "box", "min": { "z": "30" },
  "max": { "z": "30 + d" } }`. The fields are `min.z`, `max.z`, … in issues.
- Shape types join the capabilities (`shapes`), so a solver can refuse,
  for example, imported geometry.
- Objects gain `enabled` (default true). A disabled object stays in the
  project and in the GUI but not in the model: the first step towards the
  geometry tree, where objects get a `parent` group and booleans combine
  children. A flat list is a tree without groups, so nothing is thrown
  away. Overlaps stay an issue in 1D; whether 3D uses priorities instead is
  decided with the tree. *Superseded on 2026-12-16: every dimension uses
  the tree's order (see [2D projects](project-2d.md)).*

### Domain

- `Faces<T>` holds the six faces and serializes only the active ones:
  padding and boundaries keep their shape in 1D (`{ "z_min": …,
  "z_max": … }`) and grow in 2D and 3D.
- The model's `extent` becomes a `Box` in meters.
- Periodic faces pair per axis; `symmetry` arrives with 2D.

### Plane waves

```
PlaneWave { direction: { theta, phi }, polarization: { angle }, amplitude }
```

- The direction of travel in spherical angles (degrees, constant
  expressions): θ from +z, φ from +x in the x–y plane. The polarization
  angle ψ turns E from θ̂ towards φ̂. At θ = 0, φ = 0 this gives
  ψ = 0 → Eₓ and ψ = 90 → Eᵧ, today's `x` and `y`. θ = 180 is today's
  `minus_z`.
- 1D allows θ = 0 or 180 only (`dimension_mismatch` otherwise), but any ψ:
  a 45° polarization becomes possible, since 1D carries both transverse
  components. 2D allows directions in the x–z plane (φ = 0 or 180).
- Later: elliptical polarization as an extra `ellipticity`.

### Ports

```
Port { face, region?: Box, modes: [Mode], reference_impedance? }

Mode
├── Tem { polarization: { angle } }      a known TEM mode (1D, and planar lines)
└── (later) Computed { index }           found by the solver's mode solver
```

- A port is a region of a face (absent: the whole face) with a list of
  modes; **each mode is a terminal**: it is excited in a run of its own and
  has its own row and column in the S-matrix. Today's dual-polarized pair
  becomes one port with `modes: [tem 0°, tem 90°]`.
- This replaces the port `polarization` added on 2026-12-15; that field
  was the 1D form of a mode choice.
- Modes that share a face must be perpendicular, whether in one port or in
  several (`port_conflict` otherwise), so each receives only its own wave.
  In 2D and 3D, ports whose regions overlap will conflict.
- The S-matrix lists terminals, `{ excitation, mode }`, instead of
  excitation ids, and setups still select excitations (all their modes).

### Outputs

- A probe's `position` is a `Point`.
- A monitor gains `region?: Box`, absent for the whole domain. A box flat
  along an axis is a plane; 2D and 3D need it, as whole-volume monitors are
  large.
- The rule that 1D fields have no z component stays a 1D rule.

### Field results

```
FieldSnapshot { frequency, grid: Grid, x, y, z }   complex, shape = grid shape
FieldSeries   { times, grid: Grid, x, y, z }       real, [times, …grid shape]

Grid
├── Rectilinear { x?, y?, z? }    coordinates per active axis, m; shape [nx?, ny?, nz?]
└── Points { positions }          [n, active axes], m; for unstructured solvers
```

- Arrays index axes in x, y, z order, skipping inactive ones, so a 1D
  snapshot is `[nz]` and a 3D one `[nx, ny, nz]`.
- Every component of a result is given on the result's grid: a solver with
  staggered components (FDTD) interpolates them to one grid. The grid
  replaces `positions`; datasets become `e0m0.grid.z`, … .
- Probes, spectra and S-parameters do not change.

### API conventions

- **Every error is JSON:** `{ code, message, issues? }`, with a
  machine-readable `code` (`not_found`, `invalid_request`, `in_use`,
  `builtin`, `not_runnable`, `no_solver`, …) listed in OpenAPI. Today most
  errors are plain text and only refused runs (409) are JSON.
- **The project file has a JSON Schema**, generated from the core types and
  served by the editor, so other tools can write projects and check them
  without the editor.
- Issue fields keep using dotted paths (`min.z`, `modes[1].polarization.angle`,
  `settings.level_db`).

### Order

Each slice changes core, both services, the FDTD, the GUI, tests and the
book together, and stays 1D in what runs:

1. (Done.) Axes, points, `Box`, `enabled` objects, `$x`/`$y` checks.
2. (Done.) Plane-wave angles; ports with modes; terminals in S-matrices.
3. (Done.) Monitor regions and the results grid.
4. (Done.) JSON errors and the project schema.

Agreed on 2026-12-15:

- 2D lies in the x–z plane, not x–y.
- Ports become regions with modes now, replacing the polarization added
  the same day.
- Field arrays are in x, y, z order, not NumPy-style z, y, x.
- Plane-wave direction and polarization are angles, not vectors.

Done: slice 1. `Point` is in `odezva-core/src/data/geometry.rs`;
`Shape::Box` replaced `Interval`; `Faces` still has only the z faces, which
grow with 2D. The extent's padding applies to z only until then.

Done: slice 2. Ports have no `region` yet: in 1D a face is a point, so it
would always be absent; it arrives with 2D as an optional field. `Terminal`
is in `excitation.rs`; `Model::terminals` lists a setup's runs.

Done: slice 4. `ErrorBody` and `ErrorCode` are in
`odezva-core/src/api_error.rs`; each code fixes its status. A middleware in
each service turns the errors axum raises itself (a body that does not
parse, an unknown route) into the same JSON. The schema is
`project_files::schema()`, served at `GET /api/project-schema`; it comes
from the same utoipa schemas as OpenAPI, so it cannot drift from the types.

Done: slice 3. `Region` is in `geometry.rs` and `Grid` in
`jobs/results.rs`. In 1D a flat region is a point: the FDTD gives the node
nearest it. Only `rectilinear` grids are produced so far.

## Solver diagnostics

Status: agreed and implemented (2026-12-15), before slice 4 of
"Dimensions". The user guide describes it in Setups, Results and the 1D
FDTD; this section keeps the reasoning.

Outputs are what any solver gives for the same request, the same way. A
researcher often also needs what one solver knows about its own run: its
mesh and time step, how the energy decayed, the waves at the ports before
any Fourier transform, the signal it actually injected. CST computes most
of this and shows little of it. **Diagnostics** expose it: data a solver
offers about its own run, which a setup can ask for and a script can
analyze.

### Principles

- **Diagnostics belong to a solver, not to the project.** What exists
  depends on the method (an FDTD has a time step and a Courant number, a
  frequency-domain solver a matrix and its residuals), so the project
  format stays solver-agnostic: each solver declares what it offers, and a
  setup, which already holds the solver's settings, asks for some.
- **Off unless asked for.** Some are large; a setup that asks for none
  costs nothing.
- **One generic result shape.** Clients cannot know every solver's data in
  advance, so a diagnostic is named values and named arrays, each array
  saying which other array is its axis. The GUI and scripts can then show
  and plot any of them without knowing it.
- **Results, not logs.** Diagnostics are stored, indexed and fetched like
  outputs, as arrays with units; free-form messages stay in progress
  reports and errors.

### Declared by the solver

```
SolverInfo { …, diagnostics: [DiagnosticSpec] }

DiagnosticSpec {
    id,             stable, such as `energy`
    name,           for people
    description,
    per_terminal,   true: one result per run (terminal); false: one per job
    cost,           a short note: "small", "one value per step per port mode"
}
```

### Asked for by the setup

```
SolverSetup { solver, settings, excitations?, diagnostics: [id] }
```

- Absent or empty means none.
- An id the setup's solver does not offer is an `invalid_setting` issue,
  like an unknown setting, on `diagnostics`.
- Changing the setup's solver keeps the ids the new solver also offers, as
  settings it also has are kept.

### Results

```
Results { outputs, diagnostics: [DiagnosticResult] }

DiagnosticResult {
    id, name,
    terminal?,                     the run's, when per_terminal
    values: { name: number | string },   with units where numbers have them
    arrays: { name: Array + axes? },     axes: names of other arrays
}
```

- `values` holds scalars: a time step, a step count, why a run stopped.
  Numbers carry an SI unit as arrays do.
- An array's `axes` name the arrays its dimensions run along, in order
  (`energy` along `time`; `eps_r` over time along `time` and `z`); an array
  without them is an axis or stands alone. One `axis` would have left
  two-dimensional arrays unplottable.
- Dataset names are unique within the diagnostic, prefixed with the
  terminal for per-run ones (`e0m0.energy`), and fetched with
  `GET /api/jobs/{id}/diagnostics/{diagnostic}/{dataset}`; the results index
  lists them with shapes, units and types, as for outputs. On disk they sit
  in `data/diagnostics/{id}/`.
- A diagnostic the solver could not produce for a run (no ports, say) is
  left out, not an error.

### GUI

- The setup editor lists the solver's diagnostics as checkboxes, each with
  its description and cost note.
- Results show a "Solver data" group under the outputs: values as a table,
  arrays plotted against their axis, every dataset downloadable as for
  outputs.

### FDTD 1D: the first set

| id | Per | Values | Arrays |
|---|---|---|---|
| `mesh` | job | dt, Courant number, smallest cells per wavelength at the top frequency | node `z`, `cell_size` (axis `cell_z`), `cell_z` |
| `materials` | job | | ε_r, μ_r, σ at the nodes or cells at t = 0, PML σ included |
| `materials_over_time` | job | the sampling step | ε_r, μ_r, σ over time at the nodes or cells; only for time-varying materials |
| `energy` | run | why the run stopped, steps taken, the final level in dB | `time`, `energy` (J/m²), `level` (dB below the peak) |
| `port_signals` | run | | `time`, the excited port's `incident` and each port mode's `outgoing` (V/m), before any Fourier transform |
| `excitation` | run | | `time`, the incident field as injected; `frequency`, `spectrum` |

- `energy`, `port_signals` and `excitation` are computed during every run
  today and thrown away; with them a run's convergence can be judged and
  S-parameters rebuilt by hand.
- `materials_over_time` takes its sampling step from a setting; it is the
  largest, at one value per sample per cell.

### Describing results

Results also show each output's parameters as the job ran them: the job
service answers `GET /api/jobs/{id}/snapshot` with the snapshot's units,
outputs and excitations in the editor's shapes, so a result stays described
after the project changes.

### Decisions

- Named "diagnostics", not "solver data" or "intermediate results"; the GUI
  groups them as "Solver data".
- Opt-in per setup, even for the small ones, so jobs carry only what was
  asked for.
- Material properties over time are a diagnostic of their own, so the
  small `materials` stays cheap.

## Implementation order

1. Shared expression fields with allowed variables, ownership check over all
   sections, issue targets and codes; versioned saved files with migrations.
2. Units, and the frequencies of interest as constant expressions (it is plain
   numbers today).
3. Materials, and objects replacing layers.
4. Domain: background, padding, boundaries.
5. Signals and excitations.
6. Outputs.
7. Simulation setups and capability checks.

Each step comes with core tests, API endpoints, events and the model check.

Running projects:

8. (Done.) Jobs, results and storage in `odezva-core`: `JobSpec`, `Job`, `Results`,
   `.npy` writing, the `Solver` trait, and a test solver that writes
   synthetic results (a Gaussian at every probe, zero fields elsewhere).
9. (Done.) Local worker pool in the app: submit, cancel, rerun, delete, job events,
   result endpoints, and recovery after a restart. Tested end to end with
   the test solver.
10. (Done.) 1D FDTD: meshing from `cells_per_wavelength` and `min_cell_size`,
    constant materials, electric, magnetic, open (PML) and periodic
    boundaries, plane-wave and port excitations, probes, monitors and both
    stop criteria. Checked against the analytic reflection and transmission
    of a slab.
11. (Done.) FDTD with varying materials: `$t` and `$z` through the
    `ExpressionRuntime`, and Debye, Lorentz and Drude dispersion.
12. (Done.) S-parameters from port runs, and spectra of probe signals.
13. (Done.) One shared recording layer for every solver's outputs, and an
    energy balance output built on it (see [Recording outputs](recording.md)).

14. (Done.) Colors as expressions and the material map (see
    [Material colors](material-colors.md)).
15. (Done.) The format ready for 2D and 3D while running 1D only, JSON
    errors and the project file schema (see "Dimensions: one format for 1D,
    2D and 3D").

Next: the 2D project definition: the x axis and its faces, 2D shapes, port
regions, plane waves in the x–z plane, the 2D geometry view and its
material map. Solvers refuse 2D through their capabilities until one runs
it.

Since then: solver programs reading a `JobSpec` on stdin, here or over
SSH, and a 1D frequency-domain solver. Later: 2D and 3D solvers.

## Decisions

Agreed on 2026-12-14:

1. **Expression units:** expressions are written in project units, as in CST
   (`w = 2` means 2 mm when the length unit is mm), and the model converts
   them to SI.
2. **Overlapping objects:** stay a model issue. Boolean shapes will combine
   objects in 2D/3D. *Superseded on 2026-12-16: the later object in the
   geometry list wins (see [2D projects](project-2d.md)).*
3. **Deleting a material in use:** rejected; the error lists what uses it.
4. **Ports in 1D:** only on the domain faces z-min and z-max.
5. **Names:** unique within each collection.
