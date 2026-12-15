# Outputs

An output is a result you ask a solver to produce. A solver produces only
what outputs request, and every result is kept per terminal (each plane
wave, each port mode).

```
Output { name, kind }

kind
├── field_probe   { field, component, position }
├── field_monitor { field, at: frequency { frequency } | times { start, end?, step }, region? }
└── s_parameters  { ports? }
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
solver's own sample points (cell centres or nodes) in metres. Results never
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
  *j* (`invalid_reference` on the setup otherwise).
- Results are over the project's frequencies of interest, sampled by the setup's
  frequency points, as a complex array `[frequency, i, j]`.
- They are **power-wave** S-parameters, referred to each port's reference
  impedance, with the domain faces as reference planes. See
  [1D FDTD](../solvers/fdtd-1d.md#s-parameters) for how they are computed.
