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
├── field_monitor { field, at: frequency { frequency } | times { start, end?, step }, region? }
├── s_parameters  { ports?, conversion? }
└── energy_balance {}
```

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
| `field` | `e`, `h`, `power_flow`, `current_density` |
| `at` | `frequency { frequency }`: the steady-state phasor at one frequency |
|  | `times { start, end?, step }`: snapshots at those times; without `end`, until the run stops |
| `region` | optional `{ min, max }`, two points of constant lengths: the box it records; absent, the whole domain |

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

At a **frequency**, the result is the complex phasor of the steady state the
structure would reach if the signal were replaced by cos(2πft) of the same
amplitude, with x(t) = Re(X e^{jωt}). Time-domain solvers compute it with a
running Fourier transform, divided by the signal's.

At **times**, the result is a series of snapshots (`start` to `end` by
`step`). Leave `end` out to record until the run stops, however long it
runs: an energy-decay run ends when it ends, not at a time you know in
advance. A monitor whose end is before its start is `invalid_interval`.
Frequency-domain solvers cannot give time snapshots.

The result gives its values on a [grid](../results.md#field-grids): the
solver's own sample points (cell centers or nodes) in meters. Results never
expose the mesh otherwise.

## S-parameters

The scattering matrix between [ports](excitations.md#port).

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

## Energy balance

Where each run's power goes, over the frequencies of interest: to each port
mode, out through each open face without a port, and into each lossy
material.

```json
{ "name": "balance", "kind": { "type": "energy_balance" } }
```

- It has no parameters and gives one result per run (terminal), like a
  probe.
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
