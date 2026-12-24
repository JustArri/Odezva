# Outputs

An output is a result you ask a solver to produce. A solver produces only
what outputs request, and every result is kept per terminal (each plane
wave, each port mode), or once with `terminal: null` for a setup that
[solves excitations together](setups.md#solving-excitations-together).
Spectra are then divided by that setup's reference signal.

```
Output { name, kind }

kind
├── field_probe   { field, component, position, band?, conversion? }
├── field_monitor { field, at: frequency { frequency } | times { start, end?, step? }, region? }
├── s_parameters  { ports?, conversion? }
├── energy_balance {}
├── port_signals  { ports?, band? }
├── voltage       { position, end, band?, conversion? }
├── current       { region, band?, conversion? }
└── far_field     { frequency, region?, step? }
```

A probe's point, a voltage's ends and a region's corners may
[anchor](geometry.md#anchors) at a node's feature, and an output may
sit in a node (`parent`), moving with it. A voltage may span the `gap`
between two flat faces. `"enabled": false` leaves an output out of the
model.

## Field probe

One field component at one point, over the whole run.

| Field | Values |
|---|---|
| `field` | `e`, `h` |
| `component` | `x`, `y` (`z` is a `dimension_mismatch` in 1D) |
| `position` | a point of constant lengths: `{ "z": … }` in 1D |

```json
{ "name": "probe", "kind": { "type": "field_probe", "field": "e", "component": "x", "position": { "z": "20" } } }
```

A time-domain solver gives a **time signal** with its **spectrum** over the
setup's frequency points; a frequency-domain solver gives the spectrum. The
spectrum is divided by the signal's spectrum, so for a 1 V/m plane wave in
vacuum it is e^{−jkz}: the field the structure gives per unit of excitation.

A position outside the domain's extent is `outside_domain`.

With a [band](#absolute-spectra), the probe also gives its absolute
spectrum over it; with a [conversion](#conversion), its conversion
functions.

## Field monitor

A field over the domain, or over a region of it.

| Field | Values |
|---|---|
| `field` | `e`, `h`, `power_flow`, `current_density`, `electric_energy_density`, `magnetic_energy_density`, `power_loss_density`; on conductors' surfaces, `surface_current`, `surface_charge` |
| `at` | `frequency { frequency }`: the steady-state phasor at one frequency |
|  | `times { start, end?, every? }`: snapshots from `start` to `end`, one every `every` time steps; without `end`, until the run stops; without `every`, at least 20 per period of the highest frequency of interest |
| `region` | optional `{ min, max }`, two points of constant lengths: the box it records; absent, the whole domain (for a surface quantity, the conductors' faces inside it; absent, every conductor's) |
| `precision` | optional: how its values are stored, compressed; served as f64 either way. `single` (default): f32, about 10× smaller than plain f64; `double`: exact, about 3×; `bits16`, `bits12`, `bits8`: integers in steps of each snapshot's peak, about 37×, 60× and 150×, off by at most half a step (1.5·10⁻⁵ of the peak for 16 bits) |

```json
{ "name": "slab field", "kind": { "type": "field_monitor", "field": "e",
  "at": { "type": "frequency", "frequency": "5" },
  "region": { "min": { "z": "25" }, "max": { "z": "45" } } } }
```

- A region records the solver's sample points inside it, edges included.
  A region flat along an axis (equal ends) is a plane; in 1D it is a point,
  and the solver gives the sample point nearest it.
- A region whose end is before its start is `invalid_interval`, and one
  that is not inside the domain's extent is `outside_domain`. Corners with
  axes the project does not have are refused (400).

- **E** and **H** give all transverse components.
- **Power flow** is the Poynting vector's z component: ½ Re(E × H\*) for a
  frequency monitor, E × H in time.
- **Current density** is σE, the conduction current.
- **Electric** and **magnetic energy density** are ½ E·D and ½ H·B in time,
  ¼ Re(E·D\*) and ¼ Re(H·B\*) averaged over a period at a frequency, in
  J/m³. D and B hold the polarization of dispersion terms.
- **Power loss density** at a frequency is ½ Re(J·E\* + J_m·H\*), averaged
  over a period in W/m³, with J = σE + jωP and J_m = σ_m H + jωμ₀M: every
  loss, conductive and dispersive. In time it is σE² + σ_m H², the
  conduction losses only, since a polarization gives back part of what it
  takes within a period.
- **Surface current** J_s = n × H (A/m) and **surface charge**
  ρ_s = n · D (C/m²) are recorded on the faces of perfect conductors and
  lossy metals, n pointing out of the metal: triangles about a cell
  across, on a [surface grid](../results.md#field-grids). The current is a
  vector, the charge a scalar whose frequency result is a complex phasor.
  Both are linear, so a combination of runs sums them. Each surface
  counts once: a metal's own faces, or another object's where it bounds a
  metal (a vacuum box cut into a block); none between two touching
  metals; both faces of a sheet thinner than a cell. On a lossy metal J_s
  is the whole current in its skin per unit width. The 3D and 2D FDTD
  record them ([3D](../solvers/fdtd-3d.md#surface-currents),
  [2D](../solvers/fdtd-2d.md#surface-currents)); 1D setups refuse them,
  and the GUI offers them in 2D and 3D projects. In 2D the surface is the
  outlines, in pieces about a cell long, and the values are per meter
  along y: J_s along y from H in the plane, J_s in the plane from H_y.
- The densities are scalars: their results are `ScalarSnapshot` and
  `ScalarSeries`. They are quadratic in the fields, so a combination of
  runs cannot sum them, as it cannot the power flow
  ([monitor quantities](../design/monitor-quantities.md)).

At a **frequency**, the result is the complex phasor of the steady state the
structure would reach if the signal were replaced by cos(2πft) of the same
amplitude, with x(t) = Re(X e^{jωt}). Time-domain solvers compute it with a
running Fourier transform, divided by the signal's.

At **times**, the result is a series of snapshots (`start` to `end` by
`step`). Leave `end` out to record until the run stops, however long it
runs: an energy-decay run ends when it ends, not at a time you know in
advance. A monitor whose end is before its start is `invalid_interval`.
Frequency-domain solvers cannot give time snapshots.

A time-domain solver takes the snapshots on its own time steps, so they
are evenly spaced and keep in step with the run: `every` is the number of
time steps between them, a whole number of at least 1. Leave it out and
the solver picks the most steps that still give 20 snapshots per period
at the end of the frequencies of interest: enough to play that frequency
smoothly. The result's `times` are those it took, and its playback shows
their spacing. A setup's [mesh preview](../solvers/capabilities.md) gives the time step,
how often each time monitor will take a snapshot and how much memory its
snapshots need.

A time monitor packs each snapshot as it takes it, at its precision, and
in a job service writes it to disk straight away, so a recording is
bounded by the disk rather than memory. Run without a job directory (a
solver library called directly, or a remote solver sending its arrays back
inline), it keeps them in memory until they take 1 GB packed: in f32 some
2.5·10⁹ values (snapshots × points × components, three for a vector
field), and stops there, the job's warnings saying so and up to when. The
warnings also name any monitor that kept more than 1 GB as f64, which
takes long to load. A monitor of the whole domain at the automatic spacing
grows fast: have it sample every so many steps, give it a start and an
end, a smaller region or a lower precision.

The result gives its values on a [grid](../results.md#field-grids): the
solver's own sample points (cell centers or nodes) in meters. Results never
expose the mesh otherwise.

## Voltage and current

The voltage along a path and the total current around a loop, over the
whole run, in 2D and 3D ([design](../design/voltage-current-monitors.md)).
Each gives a time signal and its spectrum as a probe does, and takes a
`band` and a `conversion` as a probe does.

| Field | Values |
|---|---|
| `type` | `voltage`: V = ∫E·dl from `position` to `end`, V |
|  | `current`: I = ∮H·dl around `region`'s rectangle, A |
| `position`, `end` | a voltage's ends, points of constant lengths: `{ x, z }` in 2D, `{ x, y, z }` in 3D |
| `region` | a current's rectangle `{ min, max }`: in 3D flat along one axis (its two ends equal there), in 2D with a width along x and z |

```json
{ "name": "V gap", "kind": { "type": "voltage",
  "position": { "x": "15", "y": "12", "z": "15" }, "end": { "x": "22", "y": "12", "z": "15" } } }
{ "name": "I inner", "kind": { "type": "current",
  "region": { "min": { "x": "7", "y": "7", "z": "15" }, "max": { "x": "17", "y": "17", "z": "15" } } } }
```

- **The path** runs along the mesh's edges, along x, then y, then z, as
  an [element's](elements.md#in-3d) does; the mesh puts lines through both
  ends. In a static field V is the potential of `position` over `end`, so
  put `position` on the signal and `end` on ground. In 2D it lies in the
  x–z plane.
- **The loop** lies on the cell centers nearest the rectangle's sides,
  where H is, and runs counterclockwise seen from the positive side of
  the axis it is flat in, so I is the current along that axis; in 2D
  along y. It is the **total** current, conduction and displacement:
  around a wire it is the wire's current plus ε dE/dt through the vacuum
  inside the loop, so keep the loop close to the wire at high
  frequencies.
- A voltage and a current of one line give its impedance V/I. The loop's
  plane lies half a cell from the path's nodes along the line, so their
  ratio carries that much delay.
- In 1D both are `dimension_mismatch`: a probe gives the field there. A
  path whose ends are one point, or a loop not flat along exactly one
  axis in 3D (or flat in 2D), is `invalid_shape`; an end outside the
  domain is `outside_domain`. A loop narrower than a cell fails the run.

## S-parameters

The scattering matrix between [ports](excitations.md#waveguide-port).

```json
{ "name": "S", "kind": { "type": "s_parameters" } }
{ "name": "S21 only", "kind": { "type": "s_parameters", "ports": [3, 4] } }
```

- `ports` lists port excitations by id; without it, every port. The matrix
  has a row and column for each mode of each listed port, in that order.
- A listed excitation that is not a port, or no ports at all, is
  `invalid_reference`. Listed excitations cannot be deleted (409).
- The setup must excite every listed port: column *j* needs a run of port
  *j* (`invalid_reference` on the setup otherwise). A setup that solves
  excitations together gives [active S-parameters and F-parameters](#active-s-parameters-and-f-parameters)
  instead.
- Results are over the project's frequencies of interest, sampled by the setup's
  frequency points, as a complex array `[frequency, i, j]`.
- They are **power-wave** S-parameters, referred to each port's reference
  impedance, with the domain faces as reference planes. See
  [1D FDTD](../solvers/fdtd-1d.md#s-parameters) for how they are computed.
- After the run, the S-matrix can be had against other reference
  impedances, and as Z and Y matrices: see
  [Results](../results.md#z-and-y-matrices-and-renormalized-s); and as
  [Touchstone files](../results.md#touchstone-files). Ports with a
  [load](excitations.md#a-ports-load) add `load_impedances`
  (`[frequency, i]`, complex Ω), which views refer S to by default.
- With a [conversion](#conversion), the conversion matrix comes with them.

### Active S-parameters and F-parameters

A setup that [solves excitations together](setups.md#solving-excitations-together)
gives an S-parameter output's active S-parameters: for each listed port
mode it drives, the outgoing wave over its own incident one with every
drive on, Sᵢ = bᵢ/aᵢ (in a linear structure Σⱼ Sᵢⱼaⱼ/aᵢ), and the impedance
the port sees, Zᵢ = Z<sub>ref,i</sub>(1 + Sᵢ)/(1 − Sᵢ). A value above 1 means the port takes in
more than it sends.

With them come the **F-parameters** of every listed port mode, driven or
not: its incident and outgoing waves divided by the reference signal's
spectrum, √(W/m²) in 1D. A port the run does not drive shows what it
receives. See [Results](../results.md) for the arrays.

## Absolute spectra

A probe's spectrum is divided by the excitation signal's: right for
materials that do not change in time, meaningless where a time-varying
material sends energy outside the signal's band. `band` asks for the
spectrum as it is, the Fourier transform of the time signal, over a band
of its own:

```json
{ "name": "behind", "kind": { "type": "field_probe", "field": "e", "component": "x",
  "position": { "z": "60" }, "band": { "start": "0", "end": "20" } } }
```

- `start` (not negative) and `end` are constant frequencies, `start` below
  `end` (`invalid_interval`), with the setup's number of frequency points.
- The values are V·s/m for E, A·s/m for H, with `x(t) = Re(X e^{jωt})`
  spectra's sign convention.
- The solver resolves frequencies up to the band's end, so a band beyond
  the frequencies of interest makes the mesh finer.
- It needs the `output_bands` [capability](../solvers/capabilities.md):
  only time-domain solvers have a time signal to transform.

## Conversion

A material modulated periodically at f_m, such as
`4 * (1 + 0.1 * sin(2 * PI * fm * $t))`, sends what comes in at f out at
f + n·f_m too, for every whole order n. A conversion splits the result
into those orders:

```json
"conversion": { "modulation_frequency": "fm", "orders": { "min": -2, "max": 2 } }
```

- On a probe it gives the **conversion functions** Hₙ(f) = Y(f + n·f_m) /
  X(f): what leaves at f + n·f_m for each unit coming in at f, over the
  frequencies of interest, as `[order, frequency]`.
- On S-parameters it gives the **conversion matrix** Sᵢⱼ,ₙ(f) =
  bᵢ(f + n·f_m) / aⱼ(f), as `[order, frequency, i, j]`. Order 0 is the
  ordinary S-matrix. It is referred to each port's own wave impedance:
  renormalizing to the reference impedances would couple all orders.
- `modulation_frequency` is a positive constant; it may use the parameter
  the material uses. The solver cannot find a period in an expression, so
  the output states it.
- `orders` are whole numbers, `min` not above `max`, each within ±64
  (`out_of_range`).
- One run gives every order only if the excitation's band is narrower
  than f_m; otherwise the orders overlap and the model warns,
  `sidebands_overlap`.
- f + n·f_m below zero is the conjugate mirror of the positive frequency.
- The solver resolves frequencies up to the end of the frequencies of
  interest plus the furthest order times f_m.
- It needs the `conversion` [capability](../solvers/capabilities.md).

## Port signals

Each listed port mode's incident and outgoing power waves over the run,
and their absolute spectra: the Fourier transforms as they are, not
divided by the excitation signal's spectrum. S-parameters and F-parameters
are transfer functions, which hold only for a linear structure; with a
diode or a time-varying material, the port signals show what it sends to
DC, to harmonics and to sidebands.

```json
{ "name": "ports", "kind": { "type": "port_signals", "band": { "start": "0", "end": "20" } } }
```

| Field | Values |
|---|---|
| `ports` | excitation ids of ports, as S-parameters' (absent or `null`: every port) |
| `band` | optional, as a [probe's](#absolute-spectra) (absent: the frequencies of interest) |

- The waves are power waves referred to each port's reference impedance:
  a = (V + R I)/(2√R) and b = (V − R I)/(2√R), √(W/m²) in 1D, at the
  port itself (a reference plane does not move them). A port no drive
  feeds has a = 0, unless its reference impedance differs from its line's.
- The spectra are X(f) = Σ x(t) e^{−j2πft} Δt, √(W/m²)·s in 1D. A tone of
  amplitude A over a time T gives |X| ≈ A T/2.
- It gives one result per run, like a probe; a joint run gives one.
- **TDR**: for each port mode driven with DC content, such as by a
  [Gaussian pulse](signals.md) from 0 Hz, the impedance profile
  Z(t) = R (A + B)/(A − B), A and B the running integrals of a and b:
  what a step sees at the port over the round-trip time. Its rise time is
  the signal's, 0.876 / f_max. On a 2D or 3D waveguide port it is in
  ohms of the line only with a [voltage path](excitations.md#line-impedance),
  whose impedance at the mode frequency it takes. See the
  [design](../design/tdr.md).
- A band beyond the frequencies of interest makes the mesh finer.
- It needs the `port_signals` output [capability](../solvers/capabilities.md):
  only time-domain solvers have the signals. See the
  [design](../design/port-signals.md).

## Energy balance

Where each run's power goes, over the frequencies of interest: to each port
mode, out through each open face without a port, and into each lossy
material.

```json
{ "name": "balance", "kind": { "type": "energy_balance" } }
```

- It has no parameters and gives one result per run (terminal), like a
  probe.
- Powers are per square meter in 1D (W/m²), per meter of y in 2D (W/m)
  and whole in 3D (W); energies likewise (J/m², J/m, J).
- Per frequency, `incident = Σ ports + Σ faces + Σ materials + Σ elements
  + residual`.
  The residual is what the other terms do not account for: within a
  percent or two in a converged run; more means too coarse a mesh or too
  short a run.
- Powers are for the signal replaced by `cos(2πft)` (amplitude kept), as
  spectra are: a port brings in ½ W/m², a plane wave of amplitude E₀
  brings in E₀²/(2η), and a voltage or current source what it delivers,
  ½ Re(V I\*) per square.
- A material absorbs through its conductivities (σ, σ_m) and its
  dispersion (Debye, Lorentz, Drude). A node on an interface splits its
  loss between the lossy materials beside it, by length.
- [Lumped elements](elements.md) have rows of their own (`element_ids`,
  `elements`): the power each absorbs, ½ Re(V I\*).
- A material that varies in time does work on the field and moves energy
  between frequencies, so the balance does not hold frequency by
  frequency: the absorbed power can be negative, and the residual large.
- Time-domain solvers add the energies of the whole run, which hold for
  time-varying materials too: injected + modulation = ports + radiated +
  absorbed + left in the domain + residual. `modulation` is the energy
  time-varying permittivities, permeabilities and elements gave the field,
  negative when they took it. Elements count in `absorbed` (their
  resistances) and in what is left (their inductances and capacitances).
- **Efficiencies**, in runs a port mode drives: the radiation efficiency
  (radiated / accepted) and the total efficiency (radiated / incident),
  where the port accepts what it brings in less what comes back to it, and
  radiated is what leaves through open faces without a port. Power
  delivered to other ports is not radiated. Both are fractions per
  frequency (`radiation_efficiency`, `total_efficiency`), and time-domain
  totals add them over the run, with the modulation counted as accepted.
  Where a port accepts almost nothing the radiation efficiency is 0.
  Details: [Efficiencies](../design/efficiencies.md).

## Far field

The field far away at one frequency, transformed from the tangential
fields on a closed surface around the structure, over a grid of
directions: its pattern, directivity, gain and realized gain, and for a
plane wave the bistatic radar cross section.

```json
{ "name": "pattern", "kind": { "type": "far_field", "frequency": "4", "step": "5" } }
```

| Field | Values |
|---|---|
| `frequency` | the frequency, positive |
| `region` | optional: the surface on the mesh nodes nearest its faces (absent: one cell inside the open faces) |
| `step` | optional: the pattern's step, degrees, at most 90 (absent: 5°), rounded to divide the circle |

- In 3D the pattern covers θ from 0 to 180° and φ from 0 to 360°; in 2D
  the angle θ around the x–z plane, from z towards x, per meter along y.
- The surface must enclose every source and scatterer, in the
  background, which must be constant and linear. Faces on walls are
  replaced by the walls' images; periodic faces are refused.
- Gain needs the run's drives at the frequency: inside the frequencies
  of interest. A run driven by one plane wave gives the radar cross
  section instead.
- 1D projects have no far field: their fields fill whole planes.
- It gives one result per run, like a probe; runs cannot be combined
  into one after the fact. It needs the `far_field` output
  [capability](../solvers/capabilities.md). See the
  [design](../design/far-fields.md).
