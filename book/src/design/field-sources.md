# Field sources

Status: implemented in the 1D FDTD (2026-12-16).

A field source imports fields recorded elsewhere, another job, another
tool or a measurement, and launches them into the model. It splits a big
problem in two: solve the source side once, record E and H on a plane,
and drive any number of variants of the other side with what crossed it.

## In the project

```
kind
└── field_source { position, direction: { theta, phi }, data }

data { start, step, e: [[Ex, Ey], …], h: [[Hx, Hy], …] }
```

```json
{ "name": "imported", "signal": 0,
  "kind": { "type": "field_source", "position": { "z": "70" },
            "direction": { "theta": "0", "phi": "0" },
            "data": { "start": 0, "step": 3.0e-12,
                      "e": [[0, 0], [0.01, 0], …], "h": [[0, 0], [2.7e-5, 0], …] } } }
```

- **`position`**: the plane, constant lengths strictly inside the domain,
  apart from elements, ports and sources, as a discrete port.
- **`direction`**: the side it launches into: in 1D θ 0 (along +z) or
  180.
- **`data`**: the tangential E (V/m) and H (A/m) every `step` from `start`,
  in seconds: plain numbers in SI, not expressions, since they are data.
  At least two samples, as many of E as of H, all finite. The project
  carries them, as projects are sent as snapshots.
- **`signal`**: only what spectra are referred to, the signal the fields
  were recorded with, so the imported job's spectra and transfer
  functions match the recording's. The data is not scaled by it.
- Capability: excitation type `field_source`.

## The wave it launches

E and H on a plane hold the waves going both ways. The source launches
the one going along its direction, d = ±1, as a plane wave of that
waveform:

E<sub>x</sub> = (E<sub>x</sub> + d η H<sub>y</sub>)/2,
E<sub>y</sub> = (E<sub>y</sub> − d η H<sub>x</sub>)/2,

with η the wave impedance at the plane. A wave recorded going along d is
launched whole; what was coming back is left out, since the replay's own
structure makes its own. That is the equivalence principle on a plane,
with the plane wave's own impedance standing in for the Green's function
of the medium.

## In 1D FDTD

The plane is a total-field/scattered-field plane inside the domain, as
plane waves use at an open face: the wave exists on the side it travels
into, and scattered waves cross the plane both ways unchanged. Each
polarization the data carries is a drive of its own; the samples are
joined by Catmull–Rom cubics, so H recorded at half steps and E and H
read at any step land where they belong. The material around the plane
must be constant, linear, non-dispersive and isotropic, for one η and an
undistorted wave.

What it brings in is that wave's power, as for a plane wave.

## In the GUI

The excitation editor has an **Import from a job** panel: pick a finished
job, and for Ex, Ey, Hx and Hy one of its probes' time signals (or none).
H is moved onto the times of E. Agents and scripts send the data
themselves.

## Checks

- A wave through a slab, recorded 20 mm behind it at 0° and 30°, then
  imported into an empty line: 20 mm further on it matches the recording
  within 1 %, along both polarizations, and the books close.
- Launched the other way, the same data, a pure forward wave, sends out
  less than 1 % of it.
- Data of mismatched lengths, a step that is not positive or values that
  are not finite are refused; so is θ other than 0° or 180° in 1D.

## Comparison

- **CST** imports near-field sources (its own, Cable and PCB Studio, and
  Sigrity NFD) on a box around a source, and farfield sources; a box of E
  and H radiates out, as the equivalence principle says.
- **Lumerical** has an import source: E and H on a plane, launched
  either way, and a total-field/scattered-field mode for it, the same as
  ours.
- **Meep** builds such sources from equivalent currents on a surface,
  with its `EquivalentSource` helpers.

## Later

In 2D and 3D, data on a grid of points on a surface (a plane, then a box
around a source), interpolated onto the mesh, and imports from files of
other tools' near-field formats.
