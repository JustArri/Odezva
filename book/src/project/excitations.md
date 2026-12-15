# Excitations

An excitation is a source: it brings energy into the domain, shaped in time
by its [signal](signals.md).

```
Excitation { name, signal, kind }

kind
├── plane_wave { direction: { theta, phi }, polarization: { angle }, amplitude }
└── port       { face, modes: [mode], reference_impedance? }

mode
└── tem { polarization: { angle } }
```

Angles are constant expressions in **degrees**.

Each **terminal** a setup selects is **solved on its own**: a plane wave is
one terminal, a port has one per mode. A setup with two ports of two modes
each makes four runs, and every result is kept per terminal,
`{ excitation, mode }`. That is what S-parameters need (column *j* of the
S-matrix comes from exciting terminal *j* alone), and it matches what CST
does by default.

## Plane wave

A uniform plane wave entering the domain.

| Field | Values | Meaning |
|---|---|---|
| `direction.theta` | degrees | Angle of travel from +z |
| `direction.phi` | degrees | Angle from +x towards +y |
| `polarization.angle` | degrees | ψ: turns E from θ̂ towards φ̂ |
| `amplitude` | constant, V/m | The peak electric field |

E points along cos ψ θ̂ + sin ψ φ̂, where θ̂ and φ̂ are the spherical unit
vectors of the direction, and H along k̂ × E. In 1D the wave travels along z,
so θ is 0 (along +z, entering through z-min) or 180 (along −z, through
z-max); anything else is a `dimension_mismatch`. Any ψ works, so a 1D wave
can be polarized at 45°.

| Wave | θ | φ | ψ |
|---|---|---|---|
| Along +z, E along +x | 0 | 0 | 0 |
| Along +z, E along +y | 0 | 0 | 90 |
| Along −z, E along +x | 180 | 0 | 180 |
| Along −z, E along +y | 180 | 0 | 90 |

Along −z, θ̂ points along −x, so ψ = 0 gives E along −x.

```json
{ "name": "incident", "signal": 0,
  "kind": { "type": "plane_wave", "direction": { "theta": "0", "phi": "0" },
            "polarization": { "angle": "0" }, "amplitude": "1" } }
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
| `modes` | at least one | The line's modes it drives and receives |
| `reference_impedance` | optional, Ω, positive | The impedance S-parameters are referred to, for every mode |

```json
{ "name": "port 1", "signal": 0,
  "kind": { "type": "port", "face": "z_min",
            "modes": [ { "type": "tem", "polarization": { "angle": "0" } },
                       { "type": "tem", "polarization": { "angle": "90" } } ] } }
```

- **Each mode is a terminal**: it is excited in a run of its own and has its
  own row and column in the S-matrix. A port with no modes is refused (400).
- In 1D a mode is a **TEM** wave of the line whose E points at the
  polarization angle, from +x towards +y. The port launches and receives only
  along it. The port above, with modes at 0° and 90°, is dual-polarized; the
  two never couple in isotropic materials, so S between them is 0.
- **Modes on one face must be perpendicular**, whether in one port or in
  several (`port_conflict` otherwise), so each mode receives only its own
  wave. In 1D a face has room for two.
- The line impedance is the wave impedance η of the material at the face
  (about 377 Ω in vacuum). Without `reference_impedance`, S-parameters are
  referred to it, so an empty line is a pure delay (|S₂₁| = 1). With, say,
  50 Ω, the same empty line is a 377 Ω line between 50 Ω references, and
  reflects.
- The port launches a wave of 1 √(W/m²) at the signal's peak (E = √η · s(t)),
  so its incident power density is known.
- The face must be `open` (`boundary_mismatch` otherwise).

Every project with ports can request [S-parameters](outputs.md#s-parameters).

## Later

Discrete (lumped) ports, current sources and imported fields. In 2D and 3D,
plane waves at any angle, ports on a region of a face (`region`), and modes
found by a mode solver.
