# Excitations

An excitation is a source: it brings energy into the domain, shaped in time
by its [signal](signals.md).

```
Excitation { name, signal, kind }

kind
├── plane_wave { direction, polarization, amplitude }
└── port       { face, polarization?, reference_impedance? }
```

Each excitation a setup selects is **solved on its own**: a setup with two
ports makes two runs, and every result is kept per excitation. That is what
S-parameters need (column *j* of the S-matrix comes from exciting port *j*
alone), and it matches what CST does by default.

## Plane wave

A uniform plane wave entering the domain.

| Field | Values | Meaning |
|---|---|---|
| `direction` | `plus_z`, `minus_z` | Where it travels. `plus_z` enters through z-min. |
| `polarization` | `x`, `y` | The direction of its electric field |
| `amplitude` | constant, V/m | The peak electric field |

```json
{ "name": "incident", "signal": 0,
  "kind": { "type": "plane_wave", "direction": "plus_z", "polarization": "x", "amplitude": "1" } }
```

The face it enters through must be `open` (otherwise `boundary_mismatch`):
a wave cannot come from behind a wall, and a periodic domain has no outside.

In a solver, the wave is injected just inside its face with a
total-field/scattered-field boundary: between that plane and the far side,
the field is the total field (incident plus scattered); behind it, only what
the structure sends back. The incident wave itself never reaches the face it
came from.

A plane wave makes no S-parameters. Use probes and monitors to see what it
does.

## Port

A port is where a transmission line meets the domain. It both launches a
wave and measures what comes out, and it defines S-parameters.

| Field | Values | Meaning |
|---|---|---|
| `face` | `z_min`, `z_max` | The domain face it sits on |
| `polarization` | `x` (default), `y` | The direction of its electric field |
| `reference_impedance` | optional, Ω, positive | The impedance S-parameters are referred to |

```json
{ "name": "port 1", "signal": 0, "kind": { "type": "port", "face": "z_min" } }
```

- In 1D a port carries one TEM mode of the line: a plane wave polarized in
  `x` or `y`. It launches and receives only that polarization, so for both,
  put two ports on the face, one `x` and one `y` (a dual-polarized port).
  Materials are isotropic, so the two polarizations never couple: S between
  an `x` and a `y` port is 0. Its line impedance is the wave impedance η of the material at
  the face (about 377 Ω in vacuum).
- Without `reference_impedance`, S-parameters are referred to that line
  impedance, so an empty line is a pure delay (|S₂₁| = 1). With, say, 50 Ω,
  the same empty line is a 377 Ω line between 50 Ω references, and reflects.
- The port launches a wave of 1 √(W/m²) at the signal's peak (E = √η · s(t)),
  so its incident power density is known.
- The face must be `open` (`boundary_mismatch` otherwise), and two ports on
  one face need different polarizations (`port_conflict`).

Every project with ports can request [S-parameters](outputs.md#s-parameters).

## Later

Discrete (lumped) ports, current sources and imported fields, and in 2D and
3D, plane waves with any direction and ports with several modes.
