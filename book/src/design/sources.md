# Voltage and current sources

Status: implemented in the 1D FDTD (2026-12-15).

Ideal sources inside the domain, as CST has beside its S-parameter
discrete ports: a voltage source drives a voltage whatever it feeds, a
current source a current. Neither is a port: they have no impedance, no
waves and no S-parameters. They drive structures that are not matched to
anything (a dipole fed by a voltage, a bias network), and give the
response to a known voltage or current.

## In the project

Two excitation kinds of their own beside the ports, not a type of
discrete port: each holds only the fields it uses, and a discrete port's
`impedance` and `modes` mean nothing to an ideal source.

```
kind
├── voltage_source { position, polarization: { angle }, pitch, voltage }
└── current_source { position, polarization: { angle }, pitch, current }
```

```json
{ "name": "drive", "signal": 0,
  "kind": { "type": "voltage_source", "position": { "z": "40" },
            "polarization": { "angle": "0" }, "pitch": "1", "voltage": "1" } }
```

- **`position`**: constant lengths, strictly inside the extent, apart from
  elements and discrete ports (`outside_domain`, `overlap`), as for
  discrete ports.
- **`polarization`**: the direction the source drives, degrees from x
  towards y. A source has one, so it is one terminal and one run; two
  directions are two sources.
- **`pitch`**: a positive constant length, the period of the array the 1D
  sheet is, as for [diodes](diodes.md#in-1d). Later dimensions give a
  source two ends instead.
- **`voltage`** (V) and **`current`** (A): the peak at the signal's peak,
  constant, in the project's voltage and current units.
- Capabilities: excitation types `voltage_source` and `current_source`.

## Idle

A run drives one terminal; every other excitation is idle, as in CST:

- an idle voltage source is a **short** along its polarization: 0 V across
  it;
- an idle current source is **open**: 0 A through it, so it is not there.

A voltage source therefore reflects what reaches it in other runs. A run
whose polarization is neither along nor across a source fails, as for
diodes: in 1D the source would need the other polarization.

## In 1D

The sheet is a square array of sources of period p, each across a gap p:

- a voltage source holds E = V/p at its node;
- a current source carries the surface current J = −I/p, the current it
  drives into the structure being I/p per square.

In an empty line of vacuum a current source sees the two halves in
parallel, so E = (I/p)·η₀/2; a voltage source launches E = V/p both ways.

## In the 1D FDTD

The source's z is a mesh breakpoint and its node follows the lumped
elements' rules. Per step, with E<sub>free</sub> the update without it:

- a voltage source sets E⁺ = V(t + Δt)/p, or 0 idle, and its current is
  what that takes, J̄ = (E<sub>free</sub> − E⁺)/cb;
- a current source adds J̄ = −(I(t) + I(t + Δt))/(2p): E⁺ =
  E<sub>free</sub> − cb·J̄.

## Energy balance

A source run has no incident wave. What it brings in is what the source
delivers, Ē·(−J̄) per square:

- the totals' `injected` is Σ Δt·Ē·(−J̄), as the source's own books have
  it, so the totals close;
- per frequency, `incident` is ½ Re(V I\*) for the signal replaced by
  cos(2πft), from Fourier transforms of E at whole steps and of the
  current at half steps, as E and H pair in the Yee scheme.

The faces read outgoing power as E²/η₀, while V·I is the grid's own
power, so the per-frequency rows part with the mesh's dispersion: 0.56 %
at 30 cells per wavelength, 0.24 % at 60. Ports do not see this, since
their incident and outgoing waves are read alike.

There are no efficiencies: they are defined for port runs.

## In the GUI

- The excitation editor offers voltage and current sources, with z, the
  polarization angle, the pitch and the voltage or current.
- The geometry strip draws them as the discrete port's marker, with + for
  a voltage source and an arrow for a current source.

## Checks

- Both drive an empty line: E = V/p, and (I/p)·η₀/2, leaving both ways;
  all they deliver leaves through the faces, and `incident` is
  (V/p)²/η₀.
- Idle: a voltage source along a plane wave's E reflects it all, one
  across it and a current source let it pass.
- A source at 30° to the run fails it.
- A voltage source driving a resistor sheet: the balance closes per
  frequency and in total.
- The model places sources like discrete ports, and checks the pitch.

## Later

- Excitations solved together: done, see
  [Solving excitations together](simultaneous.md).
- Voltage and current monitors, to read a source's impedance: built
  ([design](voltage-current-monitors.md)).
