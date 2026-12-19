# Line impedance for waveguide ports

Status: built (2026-12-19). Phase 3 of the
[voltage and current monitors](voltage-current-monitors.md#phases).

A 2D or 3D waveguide port refers its S-parameters to modes of unit power
([2D](fdtd-2d-ports.md#impedance), [3D](fdtd-3d-ports.md)). That needs
no impedance, but a circuit view does: S against 50 Ω, Z and Y
matrices in ohms, TDR, a port's voltage and current. Those need a
**line impedance**, and a line impedance needs a voltage or a current,
which need a path or a loop on the port's face.

## What others do

- **CST** asks for an integration line on a waveguide port for its line
  impedance and voltage; without one the S-parameters are normalized to
  the modes. The line also fixes the mode's polarity.
- **HFSS** has integration lines on wave ports. It computes a TEM-like
  impedance from the power and the current (Zpi), and with a line also
  from the power and the voltage (Zpv) or the voltage and the current
  (Zvi). The line also sets the mode's phase.
- **Tidy3D**'s microwave plugin and **COMSOL** take a voltage integral,
  a current integral or both: power and voltage give Z = |V|² / 2P,
  power and current 2P / |I|², and both V / I.
- **openEMS** builds its lumped and microstrip ports from voltage and
  current probes, Z = V / I.

## Decided

Chosen on 2026-12-19:

- **A path, a loop or both.** A voltage path alone gives
  Z = |V|² / 2P, a current loop alone 2P / |I|², and both V / I. In 2D
  only a path: a 2D loop measures current along y, not along the line.
- **On each mode**: a port with several modes, such as a coupled line's
  even and odd modes, needs a path for each.
- **Following frequency**: Z comes from the mode solves the ports
  already make at every frequency point, and S is renormalized at each
  frequency, so a dispersive line's Z(f) is right.
- **Referred to the line by default**: with a path but no
  `reference_impedance`, S stays referred to the line impedance, so its
  values are unchanged except for their sign, which the path fixes. Z
  and Y matrices, TDR and the port's voltage and current then use the
  line impedance.

## The project

```text
Mode::Eigenmode { system?, number, voltage?, current? }
Mode::Tem       { polarization,    voltage?, current? }

voltage: { position, end }   // points in the face's tangent axes
current: { min, max }        // a rectangle in them, 3D only
```

```json
{ "name": "in", "signal": 0,
  "kind": { "type": "waveguide_port", "face": "z_min",
            "reference_impedance": "50",
            "modes": [ { "type": "eigenmode", "number": 1,
                         "voltage": { "position": { "x": "15", "y": "12" },
                                      "end": { "x": "22", "y": "12" } },
                         "current": { "min": { "x": "7", "y": "7" },
                                      "max": { "x": "17", "y": "17" } } } ] } }
```

- **Points in the face**: like a port's `region`, a path's points and a
  loop's rectangle give only the face's tangent axes: x and y on z
  faces, y and z on x faces, z and x on y faces; in 2D x on z faces and
  z on x faces. The face fixes the rest.
- **The path** runs along the face's mesh edges from `position` to
  `end`, along x, then y, then z, as a voltage monitor's. Its ends snap to
  the nearest mesh lines, which the mesher puts through them. Put
  `position` on the signal conductor and `end` on ground: V is the
  potential of `position` over `end`.
- **The loop** lies on the cell centers nearest its sides, as a current
  monitor's, around the signal conductor. It runs counterclockwise seen
  from inside the domain, so I is the current flowing into the domain.
- **`reference_impedance`** is allowed on a 2D or 3D port when every
  mode of it has a path or a loop, and refused otherwise, naming the
  mode without one. It applies to every mode of the port, as in 1D.
- **2D impedances are for 1 m of y**, as 2D's elements are: a
  parallel-plate line 10 mm high has η₀ · 10 mm per meter along y,
  3.77 Ω.

### Checks

Refused before a run:

- A path or loop in 1D; a loop in 2D; a path on a 2D `te_y` mode, whose
  E is along y and has no voltage in the plane.
- A path or loop outside the port's region (or face), a path whose two
  ends take one node, and a loop narrower than a cell.
- A path or loop on a port whose face has losses: the line impedance
  would be complex, and the renormalization takes real ones. Later, with
  lossy ports in 3D.

Warned:

- **An end not on a conductor**: V then depends on where the path stops.
- **A loop cutting a conductor**, as for current monitors.
- **Definitions that disagree**: with both a path and a loop, when V / I
  and |V|² / 2P differ by more than 5 %, the mode is not TEM-like, and
  its line impedance depends on the definition.
- **V or I near zero** at some frequency: the path or loop misses the
  mode's field there; Z is left out at those frequencies (NaN), and S
  stays referred to the mode.

## In the solvers

The port's mode solver has each mode's profile (e, h) on the face at
each frequency point, normalized to unit power: ½ Re ∫ (e × h\*)·n = 1,
in W in 3D and W per meter of y in 2D.

- **V and I from the profile**: V = Σ e·dl along the path's edges and
  I = Σ h·dl around the loop's dual edges, exactly where the profile
  holds them, as the monitors sum E and H. They cost a few dozen terms per
  frequency, after the run, beside β(f).
- **Z(f)**: |V|² / 2 with a path alone, 2 / |I|² with a loop alone, and
  Re(V / I) with both, since P = 1. A line impedance is real (the face is
  lossless); with both, V / I's imaginary part is the grid's half cell
  between e and h, and is dropped.
- **The sign**: the mode's sign is fixed today by its largest E
  component being positive. With a path, the profile is flipped so that
  Re V > 0 at every frequency, and with only a loop so that Re I > 0. The
  launched profile and the measuring basis are flipped likewise before
  the run, so S₂₁ between two ports has the phase a circuit expects, and
  reversing one path turns S₂₁'s sign, as it should.
- **Renormalization**: waves of a unit-power mode are power waves
  referred to Z(f), real. The S-matrix is moved to its reference planes,
  then renormalized at each frequency from Z(f) to each terminal's
  reference: `reference_impedance` if given, else Z(f) itself, which
  leaves it unchanged. A terminal without a path keeps its wave
  impedance, as today. Active S-parameters and F-parameters are
  renormalized the same way, frequency by frequency.
- **The conversion matrix** of a time-varying run stays referred to the
  modes, as today: its orders link different frequencies, and with them
  different Z.
- **Port signals and TDR** are in the time domain, with one profile, the
  mode frequency's. They take Z at the mode frequency, Z_m: a port's
  voltage and current are V = √Z_m (a + b) and I = (a − b) / √Z_m, its
  waves are referred again to the reference impedance from them, as 1D's
  are, and TDR gives Z(t) = R (A + B) / (A − B) with R that reference. On
  a dispersive line, TDR is right at the mode frequency's impedance, as
  a step's average is.

## Results

The S-matrix result gains two optional arrays, so stored results stay at
version 1:

```text
SMatrix {
    ...
    reference_impedances,          // Ω, per terminal, as today
    line_impedances?,              // Ω, [frequency, terminal]: NaN without a path or loop
    reference_impedance_spectrum?, // Ω, [frequency, terminal], where a reference follows its line
}
```

- **`reference_impedances`** keeps one value per terminal: the given
  reference, or for a terminal referred to its line, its line impedance
  at the mode frequency, so a client that reads only it gets a sensible
  number.
- **`reference_impedance_spectrum`** is present when any terminal's
  reference follows its line. The [network request](network-parameters.md)
  (renormalized S, Z, Y), combining runs and the GUI's plots read it
  when it is there.
- **Touchstone export** needs one reference per port: a terminal whose
  reference follows its line is renormalized to its value at the mode
  frequency, and the export says so in a comment line.
- **The port-modes survey** (`POST /api/jobs/port-modes`) gives each
  listed mode's V, I and Z at the mode frequency, so a path can be
  checked before running.
- The ports diagnostic gives each mode's Z(f) beside β(f), and which
  definition made it.

## In the GUI

- The port form gets a **Voltage path** and a **Current loop** section
  per mode, with the face's two tangent axes (one in 2D), off by
  default; the reference impedance field is enabled once every mode has
  one. Switched on, a 2D path spans the port's stretch of face, a 3D
  path runs from the face's middle out along its first tangent axis, and
  a loop takes the middle half; `te_y` modes get no path.
- The 2D canvas and the 3D view draw the selected port's paths and loops
  on its face, with the voltage monitor's dot and arrow and the current
  monitor's loop arrow, snapped to the mesh while it is shown
  (`src/lib/integrals.ts`).
- The mode survey shows each listed mode's Z, V and I under its port's
  table, and the S-parameter view plots the line impedance over
  frequency, its axis at least ±1 % wide so a flat Z reads as flat.

## Tests

Built:

- **A coaxial line** in 3D, 3 mm inside 10 mm, from the port-modes
  survey: 72.41 Ω from a path, 72.74 Ω from a loop (on another mesh: the
  path's ends add mesh lines) and 72.41 Ω from both, against 72.24 Ω.
  With both on one mesh V·I is the mode's 1 W exactly, so V/I and
  |V|² / 2P agree.
- **Its S-matrix against 50 Ω**: 30 mm of line between 50 Ω references
  has the |S₁₁| and |S₂₁| of a line section within 2.2·10⁻³.
- **A parallel-plate line** in 2D, `tm_y`: Z = η₀ d for 1 m of y within
  0.5 %, and V² = Z.
- **A dispersive line**: a 2D parallel-plate line half filled with
  εr 4, whose Z(f) runs from 2.2 to 6.1 Ω across 1–10 GHz. Referred to
  its own line its |S| is the modes'; against 20 Ω it is that S
  renormalized per frequency to 10⁻⁹; reversing one path turns S₂₁'s sign
  and leaves S₁₁ alone.
- **TDR** on a 2D parallel-plate line whose gap narrows from 20 to
  10 mm reads η₀ · 20 mm and then η₀ · 10 mm within 2 %.
- **The checks**: a path on `te_y`, a loop in 2D, a path along the
  normal, `reference_impedance` with a mode lacking a path, points with
  another face's axes, a path in 1D or on a discrete port. A lossy face
  is refused as before: ports refuse conducting media at their face.

## Phases

1. **The project and the solvers**: the `voltage` and `current` fields
   and their checks in `odezva-core`, V, I and Z(f) from the 2D and 3D
   mode solvers, the sign, the per-frequency renormalization, port
   signals and TDR, the results' arrays, the network request and
   Touchstone export, the survey, tests as above.
2. **The GUI**: the form's sections, the paths and loops drawn on the
   face, Z in the survey and the plots.

## Not proposed

- **Paths off the face**: a path inside the domain measures a mixture of
  the port's mode and whatever else is there; the face's own profile is
  exact.
- **A port-wide path**: wrong for a port with several modes.
- **Naming voltage and current outputs**: it would tie excitations to
  outputs, and a port's path must lie in its face anyway.
- **Complex line impedances** for lossy faces, with Kurokawa's power
  waves: with lossy ports, later.
