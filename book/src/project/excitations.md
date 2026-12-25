# Excitations

An excitation is a source: it brings energy into the domain, shaped in time
by its [signal](signals.md). Plane waves and ports bring in waves; voltage
and current sources are ideal sources inside the domain, a current
density spreads its current over a region, and a field source launches
fields recorded elsewhere.

```
Excitation { name, signal, kind }

kind
├── plane_wave     { direction: { theta, phi }, polarization: { angle }, amplitude,
│                    ellipticity?, reference_frequency? }
├── waveguide_port { face, modes: [mode], region?, reference_impedance?, reference_plane?,
│                    direction? }
├── discrete_port  { position, modes: [mode], impedance? }
├── voltage_source { position, polarization: { angle }, pitch, voltage }
├── current_source { position, polarization: { angle }, pitch, current }
├── current_density { region: { min, max }, polarization: { angle }, density }
└── field_source    { position, direction: { theta, phi }, data }

mode
├── tem       { polarization: { angle }, voltage?, current? }
└── eigenmode { system?, number, voltage?, current? }

voltage: { position, end }     a path in the face, 2D and 3D waveguide ports
current: { min, max }          a loop in the face, 3D waveguide ports
```

Angles are constant expressions in **degrees**.

Each **terminal** a setup selects is **solved on its own**: a plane wave is
one terminal, a port (of either kind) has one per mode, and a voltage or
current source or a current density is one terminal. A setup with two ports of two modes
each makes four runs, and every result is kept per terminal,
`{ excitation, mode }`. That is what S-parameters need (column *j* of the
S-matrix comes from exciting terminal *j* alone), and it matches what CST
does by default.

Any point of an excitation may [anchor](geometry.md#anchors) at a
node's feature, and an excitation may sit in a node (`parent`), so a
port moves with its line. A discrete port or a source may span the
`gap` between two flat faces. `"enabled": false` leaves an excitation
out of the model.

## Plane wave

A uniform plane wave entering the domain.

| Field | Values | Meaning |
|---|---|---|
| `direction.theta` | degrees | Angle of travel from +z |
| `direction.phi` | degrees | Angle from +x towards +y |
| `polarization.angle` | degrees | ψ: turns E from θ̂ towards φ̂ |
| `amplitude` | constant, electric field unit (V/m by default) | The peak electric field |
| `ellipticity` | constant from −1 to 1, optional | Minor over major axis of E's ellipse: 0 (or absent) linear, ±1 circular |
| `reference_frequency` | constant above 0, frequency unit, optional | Where the wave is exactly elliptical; absent means the middle of the frequencies of interest |

An **elliptical** wave has its major axis along ψ with `amplitude`, and its
minor axis along k̂ × E with |ellipticity| times that. A positive
ellipticity turns E from the major axis towards the minor one,
right-handed about the direction of travel (IEEE). A pulse has no single
phase, so the minor axis is a quarter period of `reference_frequency`
late, or the major axis is for a negative ellipticity. At that frequency
the wave is exactly elliptical; at f, the two axes are 90° · f / f_ref
apart. CST makes its elliptical waves the same way.

```json
{ "type": "plane_wave", "direction": { "theta": "0", "phi": "0" },
  "polarization": { "angle": "0" }, "amplitude": "1",
  "ellipticity": "1", "reference_frequency": "5" }
```

E points along cos ψ θ̂ + sin ψ φ̂, where θ̂ and φ̂ are the spherical unit
vectors of the direction, and H along k̂ × E. In 1D the wave travels along z,
so θ is 0 (along +z, entering through z-min) or 180 (along −z, through
z-max); anything else is a `dimension_mismatch`. Any ψ works, so a 1D wave
can be polarized at 45°. In 2D the wave travels in the x–z plane, at any θ
with φ 0° or 180° (otherwise `dimension_mismatch`); in 3D, in any
direction. An oblique wave enters through every face it travels away
from, except periodic ones, as in a Bloch cell under oblique incidence.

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

Every face it enters through must be `open` (otherwise `boundary_mismatch`):
a wave cannot come from behind a wall, and a periodic domain has no outside.
A wave that travels along periodic faces only enters through none, which is
a `boundary_mismatch` too.

A wall the wave travels beside must already suit it, also
`boundary_mismatch` on `polarization.angle`: E must cross an `electric`
face, and H a `magnetic` one, since the wall holds the field along it at
0. Along z between electric x faces, that is E along x (ψ = 0°); between
magnetic x faces, E along y (ψ = 90°). An elliptical wave turns E through
both directions, so no such wall suits it. With E along an electric wall,
only the total field would obey the wall: the injected and scattered
fields would not, and both would be wrong.

In a solver, the wave is injected just inside its face with a
total-field/scattered-field boundary: between that plane and the far side,
the field is the total field (incident plus scattered); behind it, only what
the structure sends back. The incident wave itself never reaches the face it
came from.

A plane wave makes no S-parameters. Use probes and monitors to see what it
does.

## Waveguide port

A waveguide port is where a transmission line meets the domain at one of
its faces. It both launches a wave and measures what comes out, and it
defines S-parameters. It was called `port` before discrete ports came;
`"type": "port"` is still read, and written back as `waveguide_port`.

| Field | Values | Meaning |
|---|---|---|
| `face` | `z_min`, `z_max`; in 2D also `x_min`, `x_max`; in 3D any of the six | The domain face it sits on |
| `modes` | at least one | The line's modes it drives and receives |
| `region` | optional; 2D `{ "start", "end" }`, 3D `{ "min", "max" }` in the length unit | The stretch of the face it takes, along x on z faces and along z on x faces in 2D; in 3D the rectangle of the face along its two tangent axes; absent, all of it |
| `reference_impedance` | optional, resistance unit (Ω by default), positive | The impedance S-parameters are referred to, for every mode; in 2D and 3D every mode needs a voltage path or current loop |
| `reference_plane` | optional, length unit | Where S-parameters are referred to: the distance out from the face, negative into the domain ([design](../design/reference-planes.md)) |
| `direction` | optional, 3D, `{ "x", "y", "z" }`, any length, either sign | The way the line runs through the face when it crosses at a slant, up to 60° off the normal; absent, along the normal ([design](../design/tilted-ports.md)) |

```json
{ "name": "port 1", "signal": 0,
  "kind": { "type": "waveguide_port", "face": "z_min",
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
- A `reference_plane` moves the S-parameters along the port's line, as if
  it went on past the face (positive) or started inside the domain
  (negative): only their phases change. The line is the medium at the face.
- The port launches a wave of 1 √(W/m²) at the signal's peak (E = √η · s(t)),
  so its incident power density is known.
- The face must be `open` (`boundary_mismatch` otherwise).

### In 2D

```json
{ "name": "in", "signal": 0,
  "kind": { "type": "waveguide_port", "face": "z_min",
            "region": { "start": "10", "end": "30" },
            "modes": [ { "type": "eigenmode", "system": "te_y", "number": 1 } ] } }
```

- A face is a line that crosses whatever guide reaches it, so a port's
  modes are **eigenmodes** of that line, solved by the solver on its own
  grid. `system` is `te_y` (E along y) or `tm_y` (E in the plane);
  `number` counts from 1 by falling effective index at the solver's mode
  frequency. Each listed mode is a terminal.
- Each mode carries **1 W per meter of y** at the signal's peak, and its
  S-parameters are referred to that, unless it has a voltage path: see
  [Line impedance](#line-impedance).
- A `region` lets several ports share a face, say the two outputs of a
  splitter. Regions run forward (`start` before `end`), lie inside the
  domain along the face, and do not overlap on one face; outside them the
  face stays open. The port puts electric walls at its region's ends (or
  the face's, where those are open), so its modes must have died out
  before them; the solver warns when they have not.
- A mode may not be listed twice on a face (`port_conflict`).
- A `reference_plane` shifts each mode by its own propagation constant.
- Below a mode's cutoff its S-parameters are 0; the solver warns when a
  cutoff falls inside the frequencies of interest, since a closed guide
  driven across it rings for a long time.
- `POST /api/jobs/port-modes` answers each port's first modes without
  running, to pick numbers from ([solver](../solvers/fdtd-2d.md#ports)).

### In 3D

```json
{ "name": "in", "signal": 0,
  "kind": { "type": "waveguide_port", "face": "z_min",
            "region": { "min": { "x": "-4", "y": "-2" },
                        "max": { "x": "4",  "y": "2" } },
            "modes": [ { "type": "eigenmode", "number": 1 } ] } }
```

- A face is a plane that crosses whatever guide reaches it; its modes are
  **eigenmodes** of that plane, solved on the solver's grid. They are
  hybrid, so an eigenmode has no `system` (`dimension_mismatch` if it
  has one); `number` counts from 1 by falling effective index at the
  solver's mode frequency.
- A `region` is a rectangle with exactly the face's two tangent axes: x
  and y on z faces, y and z on x faces, z and x on y faces
  (`dimension_mismatch` otherwise). Regions on one face may not overlap.
- Where a face's first mode is **degenerate** (a square guide, an empty
  periodic cell), the modes of the set are turned so that mode 1 has its
  mean E along the first tangent axis and mode 2 along the second; a
  `tem` mode takes the combination of mode 1's set whose E points along
  its angle, from the first tangent axis towards the second. In a closed
  box TEM modes have no mean E: there a `tem` mode of a degenerate set
  (two conductors in one shield) takes the combination its voltage path
  sees most, apart from the port's modes before it, so a path from each
  conductor to the shield gives each its own mode; without a path the
  run is refused.
- Each mode carries **1 W** at the signal's peak, and its S-parameters
  are referred to that, unless it has a voltage path or current loop.

### Lines at a slant

A line that crosses its face at a slant, a coaxial feed entering at an
angle or a guide cut obliquely, takes a `direction` along it:

```json
{ "type": "waveguide_port", "face": "z_min",
  "direction": { "x": "0.5", "y": "0", "z": "0.866" },
  "modes": [ { "type": "eigenmode", "number": 1 } ] }
```

- The port solves its modes on the plane **across the line**, not the
  face, and launches and measures them along it. A port along the
  normal is a straight port.
- It may lean any way up to **60°** off the face's normal; more, or a
  zero vector, is refused (`out_of_range`), as is a direction in 1D or
  2D (`dimension_mismatch`).
- The `reference_plane` lies across the line, through the middle of the
  port's rectangle, and moves along the line.
- Its modes take **no voltage path or current loop**: they are referred
  to 1 W.
- The line runs on through the PML beyond the face, so it drifts
  sideways there: the port's rectangle needs room for it through most
  of the PML's depth, and the solver says how much more it needs.
- A straight port on a slanted line is refused, as the structure
  changes between its face and its measuring plane.
- The staircased walls of a slanted line set its width only to a part
  of a cell, so expect a few percent of reflection, more near a guide's
  cutoff; subpixel smoothing helps a coaxial line.

### Line impedance

A 2D or 3D port's mode has no impedance of its own in ohms until a
voltage path, a current loop or both say what its voltage and current
are ([design](../design/port-line-impedance.md)):

```json
{ "type": "eigenmode", "number": 1,
  "voltage": { "position": { "x": "15", "y": "12" }, "end": { "x": "22", "y": "12" } },
  "current": { "min": { "x": "7", "y": "7" }, "max": { "x": "17", "y": "17" } } }
```

- Points give exactly the face's tangent axes, as a `region`: x and y on
  z faces, y and z on x faces, z and x on y faces; in 2D x on z faces
  and z on x faces (`dimension_mismatch` otherwise).
- **`voltage`** runs along the face's mesh edges from `position` to
  `end`, along x, then y, then z; the mesher puts lines through its ends.
  Put `position` on the signal conductor and `end` on ground: V is the
  potential of `position` over `end`, and fixes the mode's sign.
- **`current`**, in 3D only, is a loop on the cell centers nearest its
  rectangle's sides, around the signal conductor; I flows into the domain.
- The **line impedance** is Z = |V|²/2P from a path alone, 2P/|I|² from a
  loop alone and V/I from both, at each frequency of interest, from the
  port's own mode solves; in 2D it is for 1 m of y.
- S-parameters are referred to it, unchanged but for their sign, or to
  `reference_impedance` if given, renormalized frequency by frequency.
  Port signals and TDR then read in ohms of the line.
- In the GUI, each mode of a 2D or 3D port has a **Voltage path** and,
  in 3D, a **Current loop** switch; the reference impedance can be set
  once every mode has one. The 2D canvas and the 3D view draw the
  selected port's paths and loops on its face, snapped to the shown
  mesh, and the S-parameter view plots each line impedance over
  frequency.
- Refused: a path or loop in 1D, on a discrete port, a loop in 2D, a path
  on a 2D `te_y` mode, and `reference_impedance` on a port with a mode
  lacking both. The run refuses a path or loop off the port's plane, a
  path whose ends take one node and a loop narrower than a cell; it warns
  when an end is not on a conductor, a loop crosses one, or, with both,
  V/I and |V|²/2P differ by more than 5 %.

## Discrete port

A discrete port is a source in series with an internal impedance, at a
point inside the domain: a [lumped element](elements.md) that drives. It
launches and receives, and defines S-parameters referred to its impedance.

| Field | Values | Meaning |
|---|---|---|
| `position` | a point of constant lengths, `{ "z": … }` in 1D, `{ "x": …, "z": … }` in 2D, `{ "x": …, "y": …, "z": … }` in 3D | Where it is, strictly inside the domain |
| `end` | 2D, optional; 3D, required; a point | The other end of the edge it spans in the plane, or of its path in 3D |
| `modes` | at least one; one in 2D | The polarizations it drives, each a terminal |
| `impedance` | optional, resistance unit (Ω by default), positive, 50 Ω by default | Its internal impedance, which the run's S-parameters are referred to |
| `load` | optional; `{ "circuit": … }`, an RLC circuit or a Touchstone block as an [element's](elements.md) | The device it feeds, such as a chip, which S-parameter views and goals are referred to by default |

```json
{ "name": "feed", "signal": 0,
  "kind": { "type": "discrete_port", "position": { "z": "40" },
            "modes": [ { "type": "tem", "polarization": { "angle": "0" } } ],
            "impedance": "50" } }
```

- In 1D a discrete port is a **sheet across the domain** at z: a sheet of
  resistance R per square in series with a source. A wave of any
  polarization sees R; each mode drives E along its polarization angle.
  Modes of one port must be perpendicular (`port_conflict`).
- A sheet in a line sees the two halves in parallel: in an empty line of
  vacuum η₀/2 ≈ 188 Ω, so a 50 Ω port there reflects S₁₁ ≈ 0.58 and a
  188 Ω port is matched.
- Like a waveguide port, it brings in 1 √(W/m²) at the signal's peak: its
  source is V_s = 2√R · s(t), and its incident and outgoing power waves are
  a = V_s/(2√R) and b = (E − V_s/2)/√R.
- Its position must lie strictly inside the domain (`outside_domain`), not
  where another discrete port or a lumped element is (`overlap`).
- Its resistance belongs to the port: in an [energy
  balance](outputs.md#energy-balance) what it takes is the port's row, not
  an absorbed element.
- In 2D it spans an edge, as a [2D element](elements.md#in-2d) does: along
  y without an `end`, or in the plane to it. Its resistance holds for 1 m
  along y, its one mode's angle is 0° or 180° along the edge, and it
  brings in 1 √(W/m). Across the middle of a parallel-plate line of height
  d it sees both halves, η₀d/2.
- In 3D it spans a path of edges, as a [3D element](elements.md#in-3d)
  does: its source and impedance on the middle edge (or the free edge
  nearest it), a perfect wire on the rest. Its one mode's angle is 0° (from `position` to `end`) or 180°, and
  it brings in 1 √W. Its S-parameters are referred to the path's ends, and
  its impedance is the device's: across a strip line of impedance Z it
  sees both halves, Z/2.

### A port's load

An antenna is often matched to a device whose impedance is complex and
changes with frequency, such as an RFID chip: 15 Ω in series with 1.3 pF
is 15 − j141 Ω at 866 MHz and 15 − j134 Ω at 915 MHz. A discrete port's
`load` describes it:

```json
"load": { "circuit": { "type": "rlc", "topology": "series",
                       "resistance": "15", "capacitance": "1.3" } }
```

The run still drives through the port's `impedance`, and the stored
S-matrix stays referred to it. The result also holds each port's load
impedance at each frequency (`load_impedances`, NaN for a port without
one), and the [network view](../results.md#z-and-y-matrices-and-renormalized-s)
and [optimization goals](sweeps-optimizations.md#optimizations) refer S to
it by default, as the power wave reflected at the load (Kurokawa), zero at
its conjugate match. For a linear structure that is exactly what driving
it through the load would give, so the run needs no complex impedance in
the time domain. Touchstone files can hold only real reference
impedances, so they keep the port's own.

- The load is an RLC circuit, in series or parallel, of constant values,
  or a Touchstone block (its fitted impedance). Values that change with
  time are refused (`variable_not_allowed`), as are diodes and netlists
  (`unsupported`).
- In the GUI it is the port's **Load** section; the S-parameters chart
  shows **The ports' own** and **Their loads** to switch.

Every project with ports of either kind can request
[S-parameters](outputs.md#s-parameters); waveguide and discrete ports mix in
one S-matrix, each referred to its own impedance.

## Voltage and current sources

An ideal source at a point inside the domain: a voltage source drives its
voltage whatever it feeds, a current source its current. Neither is a
port, so neither has S-parameters or a row in an energy balance.

| Field | Values | Meaning |
|---|---|---|
| `position` | a point of constant lengths, `{ "z": … }` in 1D, `{ "x": …, "z": … }` in 2D, `{ "x": …, "y": …, "z": … }` in 3D | Where it is, strictly inside the domain |
| `end` | 2D, optional; 3D, required; a point | The other end of the edge it spans in the plane, or of its path in 3D |
| `polarization` | `{ "angle": … }`, degrees | The direction it drives, from x towards y; in 2D 0° along its edge or 180° |
| `pitch` | a positive constant length | The period of the array of sources: across the 1D sheet, or along y in 2D |
| `voltage` | constant, voltage unit (V by default) | A voltage source's peak, at the signal's peak |
| `current` | constant, current unit (A by default) | A current source's peak, at the signal's peak |

```json
{ "name": "drive", "signal": 0,
  "kind": { "type": "voltage_source", "position": { "z": "40" },
            "polarization": { "angle": "0" }, "pitch": "1", "voltage": "1" } }
```

- While another excitation's run drives, as in CST, an idle **voltage
  source is a short** along its polarization and an idle **current source
  is open**. A voltage source therefore reflects waves of its polarization
  in other runs.
- In 1D a source is a **sheet across the domain** at z: a square array of
  sources of period p, each across a gap p. A voltage source holds
  E = V/p; a current source drives the surface current I/p, so in an empty
  line of vacuum E = (I/p)·η₀/2.
- In 1D a run's polarization must lie along a source or across it; at
  another angle the run fails.
- In 2D a source spans an edge, as a [2D element](elements.md#in-2d)
  does: along y, sources of the pitch in series, or in the plane, sources
  of the pitch side by side along y. Across a parallel-plate line of
  height d a voltage source holds Eₓ = V/d, and a current source of I with
  a pitch of 1 m drives I η₀d/2 across it.
- In 3D a source spans a path of edges, as a [3D element](elements.md#in-3d)
  does: one source on the middle edge, at 0° from `position` to `end` or
  at 180°, and `pitch` plays no part. A voltage source of V holds
  E = V/Δ on that edge, Δ its length.
- Its position must lie strictly inside the domain (`outside_domain`),
  not where an element, a discrete port or another source is (`overlap`).
- In an [energy balance](outputs.md#energy-balance) what a source brings
  in is what it delivers, ½ Re(V I\*) per frequency.

## Current density

An impressed current density J over a region, J(r) s(t): a current
source spread out.

| Field | Values | Meaning |
|---|---|---|
| `region` | `{ "min": …, "max": … }`, constant lengths | Where it flows: inside the domain, with a length along every axis |
| `polarization` | `{ "angle": … }`, degrees | The direction J points, from x towards y |
| `density` | A/m², SI; may use `$x`, `$y`, `$z` | J at the signal's peak |

```json
{ "name": "beam", "signal": 0,
  "kind": { "type": "current_density",
            "region": { "min": { "z": "20" }, "max": { "z": "50" } },
            "polarization": { "angle": "0" }, "density": "1000" } }
```

- The density may vary in space, not in time: the signal gives its time.
- While another excitation drives, it is not there.
- In an [energy balance](outputs.md#energy-balance) what it brings in is
  what it delivers, −½ Re ∫ E·J\* per frequency.

See [the design](../design/current-densities.md).

## Field source

Fields recorded elsewhere, imported onto a plane: it launches the wave
they carry along its direction.

| Field | Values | Meaning |
|---|---|---|
| `position` | a point of constant lengths | The plane, strictly inside the domain |
| `direction` | `{ "theta": …, "phi": … }`, degrees | The side it launches into: in 1D θ 0 or 180 |
| `data` | `{ start, step, e, h }`, SI numbers | Tangential E `[[Ex, Ey], …]` (V/m) and H `[[Hx, Hy], …]` (A/m) every `step` from `start` (s) |

- It launches (E<sub>x</sub> + d η H<sub>y</sub>)/2 and
  (E<sub>y</sub> − d η H<sub>x</sub>)/2, the part travelling along d = ±1.
- Its signal is only what spectra are referred to: the signal the fields
  were recorded with.
- The material around the plane must be constant, linear, non-dispersive
  and isotropic.

See [the design](../design/field-sources.md).
