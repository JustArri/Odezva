# Odezva project model

Status: agreed design. Nothing here is implemented yet beyond what
"Current state" lists.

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
   of setups, each for one solver kind. A solver job is a snapshot of the
   project plus one setup, and runs on a worker (see "Jobs").
4. **Solvers declare capabilities.** The model check reports what a chosen
   setup cannot handle ("the frequency-domain solver does not support
   time-varying ε"). The project itself never forbids a feature because some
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

## Current state

Implemented in `odezva-core` and `odezva-app`:

- Project: name, units (default mm, GHz, ns), frequency range as constant
  expressions, revision, dirty flag; saved files are versioned and migrated
  on load.
- Parameters: the expression `Engine`, with per-expression status and
  variable dependencies.
- Expression fields (`ExprField`) with allowed variables and value ranges,
  used by every section through the `FieldSet` trait.
- Materials: built-in Vacuum and PEC, normal materials with varying bulk
  properties and constant dispersion terms.
- Domain: 1D, background material, padding and boundaries per face.
- Objects: 1D intervals with a material, replacing layers.
- Signals: built-in Gaussian, modulated Gaussian, waveform expressions of
  `$t`.
- Excitations: 1D plane waves and ports.
- Outputs: field probes, field monitors and S-parameters.
- Simulation setups (time and frequency domain) and solver capabilities.
- Every collection (materials, objects, signals, excitations, outputs, setups) uses one
  `Collection<Id, T>` for stable ids, unique names and id order.
- Model: SI values of the frequency range, the domain with its extent, the
  used materials, the objects, the used signals with their bands, the
  excitations and the outputs, and issues with target, field and code.
- API: projects, units, frequency range, parameters, materials, domain,
  objects, signals, excitations, outputs,
  model, saved
  projects, events. `generate-api <dir>` writes `openapi.json` for the
  frontend's orval client, as in aaw.

This document generalizes layers into objects with materials and adds the
missing sections.

## Project structure

```
Project
├── name, description
├── version                   saved-file version, for migrations
├── units                     display units for expressions
├── frequency_range           band of interest (expressions)
├── parameters                the expression Engine
├── materials                 library: id → Material
├── domain                    dimension, background material, padding, boundaries
├── objects                   id → Object (shape + material)
├── signals                   library: id → Signal (waveforms)
├── excitations               id → Excitation (plane wave, port, …)
├── outputs                   id → Output (probe, field monitor, …)
└── setups                    id → SimulationSetup (one solver each)
```

Every collection uses stable ids (`StableIndexVector`), and names are unique
within a collection. The API addresses entities by id; names exist for
people, agents and error messages.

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
| Signal waveform | `$t` |
| Everything else | none |

"Everything else" includes the frequency range, units-dependent sizes,
geometry, padding, dispersion parameters, excitation and port settings,
output positions, frequencies and times, and setup settings. A time- or
space-dependent frequency range, for example, has no meaning.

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
  default background) and **PEC** (id 1). They can be renamed and recoloured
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
- Later kinds fit the same enum: anisotropic (tensor properties), lossy metal
  (surface impedance), nonlinear, tabulated dispersion data.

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
  together with their extra faces. Per-face values are `Faces<T>` with
  `z_min` and `z_max`.
- Boundaries are `electric`, `magnetic`, `open` and `periodic`. `Symmetry`
  comes with 2D/3D: in 1D a symmetry plane is the same as an electric or
  magnetic wall.
- New projects get the Vacuum background, zero padding and open boundaries.
- Padding is constant and not negative. The model computes the domain's
  `extent` (in metres) when every object and padding value is known.
- Model issues: `empty_domain` when there are no objects, and
  `boundary_mismatch` when only one of two opposite faces is periodic.
- The background material counts as used: it is in the model's materials,
  and deleting it is rejected.

## Objects

```
Object { name, material: MaterialId, shape: Shape }

Shape
├── Interval { start, end }           1D
├── (later 2D) Rectangle, Polygon, Circle
└── (later 3D) Brick, Cylinder, Sphere, Extrusion, Boolean, Imported
```

- A shape must match the domain dimension; a mismatch is a model issue.
- Overlapping objects are a model issue, as today. Boolean shapes will be the
  way to combine objects in 2D/3D.
- Layers became `Interval` objects with a material; the API's `layers` are
  now `objects`.
- An object must refer to an existing material; unknown materials are
  rejected (400) and checked again on load.

## Signals

A signal is a waveform that excitations refer to. Signals are a library, so
several excitations can share one.

```
Signal { name, kind: SignalKind }

SignalKind
├── Gaussian                    derived from the project frequency range
├── ModulatedGaussian { center, bandwidth }
└── Expression { waveform: expr of $t, duration }
```

- Every project has a built-in default Gaussian signal.
- Frequency-domain solvers use only the band (frequency range or the
  Gaussian's band). Time-domain solvers use the waveform.

Implemented:

- The built-in signal is a `gaussian` named "Gaussian" (id 0). Its band is
  the project frequency range. It can be renamed, but not deleted or changed
  in kind.
- `modulated_gaussian { center, bandwidth }`: constant, positive
  frequencies; the band is `center ± bandwidth / 2`, so the model reports a
  bandwidth over twice the centre as `out_of_range`.
- `expression { waveform, duration }`: the waveform may use `$t` only; the
  duration is a constant, positive time. Its band is not analysed (`None`).
- Signals are unit-free; excitations scale them.
- The model includes and checks only the signals excitations use, with their
  band in Hz.
- Deleting a signal an excitation uses is rejected (409) and lists the users.

## Excitations

```
Excitation { name, signal: SignalId, kind: ExcitationKind }

ExcitationKind
├── PlaneWave { direction, polarization, amplitude }
└── Port      { face, reference_impedance, modes }
```

- **Plane wave:** in 1D, the direction is +z or −z and the polarization is x
  or y. In 3D, direction and polarization become vectors.
- **Port:** a port sits on a domain face; in 1D, z-min or z-max with the
  plane-wave (TEM) mode. Ports define S-parameters: every project with ports
  can request them.
- Later: discrete (lumped) ports, current sources, field imports.

Implemented:

- `plane_wave { direction: plus_z | minus_z, polarization: x | y,
  amplitude }`; the amplitude is the peak electric field in V/m.
- `port { face: z_min | z_max, reference_impedance }`, in Ω (positive). The
  1D port has the single TEM mode, so there is no mode list yet.
- An excitation without `signal` uses the built-in Gaussian; an unknown
  signal is rejected (400) and checked again on load.
- Model issues: a port on a face whose boundary is not `open`
  (`boundary_mismatch`) and two ports on one face (`port_conflict`).

## Outputs

Outputs are physical results a solver should produce.

```
Output { name, kind: OutputKind }

OutputKind
├── FieldProbe   { field: E | H, component, position }
├── FieldMonitor { field: E | H | PowerFlow | CurrentDensity, at: FrequencyPoint | TimeSamples }
└── SParameters  { ports: all | list }
```

- A probe records a field at one point; a time-domain solver gives a time
  signal, a frequency-domain solver values at its frequencies.
- A monitor records a field over the whole domain at given frequencies or
  times.
- Later: far field, energy, voltage and current integrals.

Implemented:

- `field_probe { field: e | h, component: x | y | z, position }`; the
  position is z in 1D, a constant length. A `z` component in 1D is a
  `dimension_mismatch` issue (1D fields are transverse), and a position
  outside the domain extent is `outside_domain`.
- `field_monitor { field: e | h | power_flow | current_density, at }` with
  `at` either `frequency { frequency }` or `times { start, end, step }`;
  all constant. A monitor ending before it starts is `invalid_interval`.
- `s_parameters { ports }`: a list of excitation ids, or absent for every
  port. Listed excitations must exist (400) and cannot be deleted while
  listed (409). In the model, `ports` is always the resolved list; a listed
  excitation that is not a port, or no ports at all, is
  `invalid_reference`.

## Simulation setups

```
SimulationSetup { name, solver: SolverSetup }

SolverSetup
├── TimeDomain {
│       mesh: { cells_per_wavelength, min_cell_size },
│       stop: EnergyDecay { level_db } | Duration { time },
│       excitations: all | list,
│   }
├── (later) FrequencyDomain { sweep: points | adaptive, tolerance, … }
└── (later) Eigenmode { mode_count, target_frequency, … }
```

- Setups are saved in the project, so a study is reproducible.
- A project can hold several setups, for example a coarse and a fine
  time-domain run, or time and frequency domain for comparison.

Implemented:

- `{ name, setup }` with `setup` tagged by `solver`:
  `time_domain { mesh, stop, excitations }` and
  `frequency_domain { mesh, points, excitations }`.
- `mesh { cells_per_wavelength, min_cell_size }`; `stop` is
  `energy_decay { level_db }` (negative) or `duration { time }`; `points` is
  a whole number of at least 1, spread over the project frequency range.
  All fields are constant expressions.
- `excitations` lists the excitations a run uses, or is absent for all of
  them. Listed excitations must exist (400) and cannot be deleted while
  listed (409). In the model the list is always resolved; an empty one is
  `invalid_reference`.

## Capabilities

Each solver kind declares what it supports:

```
Capabilities {
    dimensions, time_varying_materials, space_varying_materials,
    dispersion, boundaries, excitations, outputs,
}
```

The model check runs the general checks once, then checks each setup against
its solver's capabilities.

Implemented: `GET /api/solvers` lists every solver kind with its
capabilities (`dimensions`, `time_varying_materials`,
`space_varying_materials`, `dispersion`, `boundaries`, `excitations`,
`signals`, `outputs`). The frequency-domain solver rejects time-varying
materials, expression signals and time-sampled monitors. Each setup gets a
`setup_issues` entry with its own field issues and `unsupported` issues
targeting the material, signal, output or domain the solver cannot handle;
only the excitations the setup selects are checked. A setup can run when
the model has no `issues` and its entry is empty.

## Model

`model/update` evaluates the whole project and returns:

- units, domain extent and boundaries in SI,
- every object with evaluated shape, material and colour,
- every material with evaluated constant properties, or which variables it
  varies with,
- excitations, signals and outputs with evaluated values,
- `issues`: general problems,
- `setup_issues`: problems per setup.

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

## Jobs

A solver job is `{ project: saved project snapshot, setup: SetupId }`. It
uses the saved form because that is self-contained and validated on load. The
worker loads the snapshot, builds the model, checks the setup and compiles
its own `ExpressionRuntime` for the expressions it needs. Workers need
`odezva-core` only, without the HTTP server.

## Saved files

A project file is the serialized `ProjectDefinition`, versioned with the
`Migrations` derive from `crates/migrations-derive` (copied from aaw, with a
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
| `/projects/{id}/frequency-range` | PUT |
| `/projects/{id}/materials`, `/{material_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/domain` | GET, PATCH |
| `/projects/{id}/objects`, `/{object_id}` | GET, POST, PUT / GET, PATCH, DELETE |
| `/projects/{id}/signals`, `/{signal_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/excitations`, `/{excitation_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/outputs`, `/{output_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/setups`, `/{setup_id}` | GET, POST / GET, PATCH, DELETE |
| `/projects/{id}/model`, `/model/update` | GET / POST |

- PATCH is atomic: if any field is rejected, nothing changes.
- Each section has an event, `{ updated: [...], deleted: [ids] }`, carrying
  the full new entities.
- `GET /projects/{id}` returns every section, so a client can load a project
  in one request.

## Implementation order

1. Shared expression fields with allowed variables, ownership check over all
   sections, issue targets and codes; versioned saved files with migrations.
2. Units, and the frequency range as constant expressions (it is plain
   numbers today).
3. Materials, and objects replacing layers.
4. Domain: background, padding, boundaries.
5. Signals and excitations.
6. Outputs.
7. Simulation setups and capability checks.

Each step comes with core tests, API endpoints, events and the model check.

## Decisions

Agreed on 2026-12-14:

1. **Expression units:** expressions are written in project units, as in CST
   (`w = 2` means 2 mm when the length unit is mm), and the model converts
   them to SI.
2. **Overlapping objects:** stay a model issue. Boolean shapes will combine
   objects in 2D/3D.
3. **Deleting a material in use:** rejected; the error lists what uses it.
4. **Ports in 1D:** only on the domain faces z-min and z-max.
5. **Names:** unique within each collection.
