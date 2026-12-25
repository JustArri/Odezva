# Lumped elements

A lumped element is a circuit at one place in the domain: a resistor, an
inductor and a capacitor, in series or in parallel, a diode, a block
from a Touchstone file, of one port or more, or a netlist of many components (`elements` in
projects and models). Elements hold no material and fill no volume.

```
Element { name, position, end?, ports?, parent?, gap?, enabled?, tags?,
          circuit, model?, state? }

position: Point                 { z } in 1D, { x, z } in 2D, { x, y, z } in 3D
end: Point                      2D: the other end of an edge in the plane;
                                3D, required: the other end of the path
ports: [{ position, end }]      3D, a multiport block's ports after the first

circuit
├── rlc   { topology, resistance?, inductance?, capacitance? }
├── diode { angle, pitch, saturation_current?, emission_coefficient?,
│           series_resistance?, junction_capacitance?, junction_potential?,
│           grading_coefficient?, depletion_coefficient?, transit_time?,
│           breakdown_voltage?, breakdown_current? }
├── touchstone { parameter, ports?, reference_impedance?, frequencies,
│                values, max_order?, error_limit?, source? }
└── netlist { angle, pitch, components }
```

```json
{ "name": "screen", "position": { "z": "37.5" },
  "circuit": { "type": "rlc", "topology": "parallel", "resistance": "376.73" } }
```

- **Topology**: `series` or `parallel`.
  - In series, Z = R + jωL + 1/(jωC), and a part without a value is a
    short.
  - In parallel, Y = 1/R + 1/(jωL) + jωC, and a part without a value is
    open.
- **Values**: `resistance`, `inductance` and `capacitance` in the
  project's [resistance, inductance and capacitance units](expressions.md#units) (Ω, nH
  and pF by default). At least one part has a value; a circuit without any
  is refused (400). Every value must be positive (`out_of_range`).
- **Time**: values may use `$t`, so a resistor can switch and a capacitor
  can be a varactor. Position variables are `variable_not_allowed`. Values
  that vary keep charge and flux (q = C V, Φ = L I) when they change, and
  the work that takes shows in the energy balance's `modulation` total.
- **Position**: constant lengths, strictly inside the domain's extent; a
  position on or outside it is `outside_domain`. A 2D edge in the plane
  may end on the extent's faces, but not run along one; a 3D path may
  also run along them. Two elements at the same
  place are an `overlap`.
- **On the geometry**: a point may anchor at a node's feature and an
  element may sit in a node (`parent`), moving with it; `"gap": true`
  spans it between two flat faces; `"enabled": false` leaves it out of
  the model. See
  [anchors](geometry.md#anchors).
- Solvers need the `lumped_elements` capability; others report the project
  as `unsupported`.

## In 1D

A 1D field fills the whole x–y plane, so an element is a **sheet across
the domain** at z, its values **per square**. It carries a surface current
J = Y E (A/m) along E, for any polarization.

Between two ports, a sheet transmits S₂₁ = 2 / (2 + η₀Y) and reflects
S₁₁ = −η₀Y / (2 + η₀Y), referred to the sheet's plane. A resistive sheet
of η₀ (376.73 Ω) a quarter wavelength in front of an electric wall absorbs
all of a normal wave at that frequency: a Salisbury screen.

## In 2D

An element spans an **edge**, its values per unit length along y
([design](../design/fdtd-2d-elements.md)):

- **Without `end`**, an edge along y through `position`: one Eᵧ (TE_y), a
  line whose RLC values or admittance hold for 1 m of it. A diode or a
  circuit is an array of its pitch in series along y.
- **With `end`**, the grid's edges from `position` to `end`, along x or z
  (`invalid_shape` otherwise): E in the plane (TM_y), a strip whose values
  hold for 1 m of it along y. A diode or a circuit is an array of its
  pitch side by side along y.
- A diode's or a circuit's `angle` is 0° (from position to end, or +y)
  or 180°.

Across a parallel-plate line of height d, whose impedance is η₀d per
metre along y, a resistor R loads it as a shunt R on 1 m of line:
S₂₁ = 2 / (2 + η₀d/R).

```json
{ "name": "load", "position": { "x": "0", "z": "30" }, "end": { "x": "10", "z": "30" },
  "circuit": { "type": "rlc", "topology": "parallel", "resistance": "2" } }
```

## In 3D

An element spans a **path of the grid's edges** between `position` and
`end`, as CST's discrete edge ports do
([design](../design/fdtd-3d.md#phase-4-elements-discrete-ports-and-sources)):

- `end` is required (`invalid_shape` without it, or where it is
  `position`). The mesh puts mesh lines through both, and the path runs
  from `position` along x, then y, then z to `end`.
- Its **device** sits on the path's middle edge and the rest is a
  perfect wire. Where the grid holds the middle edge at 0 or a
  conductor's wall cuts it, the device takes the free edge nearest the
  middle instead: a part from pad center to pad center gets the edge
  across the gap between its pads. The device sees V = E Δ across that edge and carries a
  current I through it: RLC values, a Touchstone block's admittance and a
  diode or a circuit are the device's own, not per length or per square.
  `pitch` plays no part.
- A diode's or a circuit's `angle` is 0° (current from `position` to
  `end`) or 180°.
- A path needs a free edge for its device: one the grid does not hold
  at 0, as it does inside a perfect conductor, on an electric or open
  face of the domain, or on the far face of a periodic axis. Nor may it share an edge with another path, a
  conductor's cut wall or a time-varying, dispersive or nonlinear
  material. A run refuses these.

```json
{ "name": "load", "position": { "x": "0", "y": "0", "z": "29" },
  "end": { "x": "0", "y": "0", "z": "31" },
  "circuit": { "type": "rlc", "topology": "parallel", "resistance": "50" } }
```

## Diodes

A `diode` is a junction diode by the **SPICE level-1 model**, its
parameters SPICE's by name, plus a temperature, a shunt conductance and a
parallel capacitance, which together give CST's diode:

| Field | Symbol | SPICE | Unit (by default) | Default | Range |
|---|---|---|---|---|---|
| `saturation_current` | I<sub>S</sub> | IS | current (A) | 10⁻¹⁴ A | positive |
| `emission_coefficient` | N | N | | 1 | positive |
| `series_resistance` | R<sub>S</sub> | RS | resistance (Ω) | 0 | not negative |
| `junction_capacitance` | C<sub>J0</sub> | CJO | capacitance (pF) | 0 | not negative |
| `junction_potential` | V<sub>J</sub> | VJ | voltage (V) | 1 V | positive |
| `grading_coefficient` | M | M | | 0.5 | 0 to below 1 |
| `depletion_coefficient` | F<sub>C</sub> | FC | | 0.5 | 0 to below 1 |
| `transit_time` | τ<sub>T</sub> | TT | time (ns) | 0 | not negative |
| `breakdown_voltage` | V<sub>BR</sub> | BV | voltage (V) | none: no breakdown | positive |
| `breakdown_current` | I<sub>BR</sub> | IBV | current (A) | 10⁻³ A | positive |
| `temperature` | T | | K | 300.15 K (27 °C) | positive |
| `shunt_conductance` | G<sub>S</sub> | | conductance (S) | 0 | not negative |
| `parallel_capacitance` | C<sub>P</sub> | | capacitance (pF) | 0 | not negative |

```json
{ "name": "detector", "position": { "z": "40" },
  "circuit": { "type": "diode", "angle": "0", "pitch": "1",
               "saturation_current": "5e-9", "series_resistance": "10",
               "junction_capacitance": "0.1", "breakdown_voltage": "3" } }
```

- **`angle`**: the direction of forward current, anode to cathode, in
  degrees from +x towards +y. Constant.
- **`pitch`**: a length, constant and positive. See below.
- Absent parameters take SPICE's defaults. Parameters may vary in time
  with `$t`; values out of their range are `out_of_range`, and a varying
  one that leaves it fails the run.
- The junction current is I<sub>S</sub> (e^(V/N·V<sub>t</sub>) − 1), with V<sub>t</sub> = kT/q at T, plus G<sub>S</sub>·V, and
  with V<sub>BR</sub>, a breakdown current −I<sub>BR</sub> (e^(−(V+V<sub>BR</sub>)/N·V<sub>t</sub>) − e^(−V<sub>BR</sub>/N·V<sub>t</sub>)) that
  reaches I<sub>BR</sub> at −V<sub>BR</sub>. The junction charge is SPICE's depletion charge (C<sub>J0</sub>,
  V<sub>J</sub>, M, linear beyond F<sub>C</sub>·V<sub>J</sub>) plus τ<sub>T</sub> times the forward current. R<sub>S</sub> lies in
  series with the junction, and C<sub>P</sub> across the whole diode.
- I<sub>S</sub> and the rest are taken as given at T, as in CST; SPICE's
  temperature scaling is not applied.
- **CST's diode** (R, C, Gs, I0, T) is `saturation_current` = I0,
  `series_resistance` = R, `shunt_conductance` = Gs,
  `parallel_capacitance` = C and `temperature` = T, with the rest at their
  defaults. Its Gs conducts only in reverse; ours at every voltage, which
  differs from it by I<sub>S</sub> in reverse and G<sub>S</sub>·V
  forward.
- The exponentials continue as straight lines beyond e⁸⁰, far past any
  physical current.
- Solvers need the `diodes` capability too.

### Bias

`bias` sets the diode's operating point, as an ideal bias tee would hold
it; without it the diode is at rest.

```json
"circuit": { "type": "diode", "angle": "0", "pitch": "1",
             "saturation_current": "5e-9", "bias": { "current": "2e-5" } }
```

- `{ "current": … }`: the DC current through the diode, in the current unit.
- `{ "voltage": … }`: the DC voltage across it, series resistance
  included, in the voltage unit.
- Both are forward positive and constant. A biased diode's parameters
  must be constant too, or the run fails.
- Runs solve the signal around the operating point: S-parameters are the
  diode's small-signal ones there for weak signals, and the bias itself
  carries no energy into the books.
- A current below −I<sub>S</sub> needs breakdown; without it the run fails.

### In 1D

A diode sheet is a **square array of diodes** of period `pitch` across the
domain: each diode sees V = E·pitch and carries J·pitch, so the sheet's
small-signal admittance per square is the diode's own (a conductance of
I<sub>S</sub>/(N·V<sub>t</sub>) at rest, in parallel with C<sub>J0</sub> + τ<sub>T</sub>·I<sub>S</sub>/(N·V<sub>t</sub>), in series with R<sub>S</sub>),
whatever the pitch. The pitch sets how strong a field drives the diodes
into their nonlinearity.

A diode conducts along its direction only. A run polarized along it drives
it (with the sign of cos between the two); a run polarized across it does
not see it; any other angle fails the run, since a 1D run holds one
polarization.

A diode is nonlinear: its S-parameters depend on how strongly the ports
drive it. Probes and their [absolute spectra](outputs.md#absolute-spectra)
show the harmonics it makes.

## Touchstone blocks

A `touchstone` element is a one-port given by its S, Y or Z at
frequencies, as a `.s1p`, `.y1p` or `.z1p` file holds them, fitted to a
passive admittance Y = G + jωC + Σ r/(jω − p):

```json
{ "name": "load", "position": { "z": "50" },
  "circuit": { "type": "touchstone", "parameter": "s", "reference_impedance": 50,
    "frequencies": [1e9, 2e9, 3e9],
    "values": [{ "re": 0.2, "im": -0.1 }, { "re": 0.15, "im": -0.3 }, { "re": 0.1, "im": -0.45 }] } }
```

- Its data are plain numbers in SI, not expressions: `frequencies` in Hz,
  increasing; `values` complex, one per frequency, S referred to
  `reference_impedance` (Ω, 50), Y in S or Z in Ω. `source` names where
  they came from and is only shown. Data of the wrong shape, or a short
  circuit, are refused (400).
- The fit uses the lowest order whose RMS error in S is within
  `error_limit` (0.01), up to `max_order` (10, at most 40), a pole pair
  counting twice; past that, the best found. The model lists it with the
  element as `block_fit`: `{ conductance, capacitance, poles: [{ pole,
  residue }], order, error }` in SI and rad/s. A fit that fails is
  `out_of_range`.
- The fit never gives energy (Re Y ≥ 0, C ≥ 0), and outside the data's
  band it is an extrapolation.
- In 1D the block is a sheet with Y per square, J = Y E, as an RLC
  element is.
- Solvers need the `touchstone_blocks` capability. In the GUI, the
  **Touchstone block** kind loads a file, version 1 or 2.0, in MA, DB or
  RI, through the [read request](#reading-a-file). See [the
  design](../design/touchstone-blocks.md).

### Multiport blocks

A block of N ports, 2 to 8, couples N paths, as a filter, a balun or an
RF switch does between its pads. In 3D only, solvers declaring
`multiport_blocks`:

```json
{ "name": "FL1",
  "position": { "anchor": { "node": "rf", "at": "FL1.1" } },
  "end": { "anchor": { "node": "rf", "at": "FL1.2" } },
  "ports": [ { "position": { "anchor": { "node": "rf", "at": "FL1.3" } },
               "end": { "anchor": { "node": "rf", "at": "FL1.2" } } } ],
  "circuit": { "type": "touchstone", "parameter": "s", "ports": 2,
    "reference_impedance": 50, "frequencies": […], "values": […] } }
```

- Port 1 is `position` to `end`, and `ports` holds the others, in the
  file's port order, each a path of edges with its device on its middle
  edge. `values` hold an N×N matrix per frequency, row by row. A block
  of N ports needs N − 1 `ports`; any other element takes none
  (`invalid_shape`). Ports may share an end, as a part's ports share
  its ground pad, but no device edge.
- Y(s) = G + sC + Σ R/(s − p) is fitted with poles shared by every
  entry, its order searched as a one-port's by the RMS error in S over
  all entries. Passivity is enforced: G and C made positive
  semidefinite, then the residues moved least, as S sees it, until
  Re Y(jω) has no negative eigenvalue from far below the band to far
  above it. `block_fit` holds `ports`, and `conductance`, `capacitance`
  and each pole's `residues` as N×N matrices row by row.
- A file that is not reciprocal (Sᵢⱼ ≠ Sⱼᵢ beyond 0.01) is fitted as it
  is, with a `nonreciprocal_block` warning. S whose I + S is singular,
  two ports joined by a short, is refused.
- Each step solves the N ports' edges together, an N×N system; on the
  GPU the CPU solves it from the E the GPU left, as for a diode.
  See [the design](../design/multiport-blocks.md).

### Reading a file

The editor reads a Touchstone file into a block, fits it and checks it,
changing nothing in the project:

```
POST /api/projects/{id}/touchstone-blocks/read
{ "file_name": "filter.ts", "content": "…", "terminals": [1, 3] }
→ { "circuit": { "type": "touchstone", "ports": 2, "port_names": ["in", "out"], … },
    "fit": { "order": 6, "error": 0.004, … },
    "notes": ["S renormalized from 50 Ω, 100 Ω to 50 Ω"],
    "nonreciprocity": 0.0 }
```

- `content` is the file, version 1 (`.sNp`, `.yNp`, `.zNp`) or 2.0
  (`.ts`). The answer's `circuit` goes into an element as it is.
- `terminals`, the file's ports to keep in the order wanted, counted
  from 1 (absent: all of them). Fewer ports than the file's give the S
  submatrix, the network with the others matched, so a coupler's
  isolated port or a waveguide port's higher modes stay terminated.
- A version 2.0 `[Reference]` gives an impedance per port. Ports of
  different impedances are renormalized, exactly, to the first port's,
  which becomes `reference_impedance`, and a note says so.
- `! Port k: name` comments, as our [exports](../results.md#touchstone-files)
  write them, give the block's `port_names`, shown in the GUI, the
  model's labels and issues. A block holds none or one per port.
- A mixed-mode file (`[Mixed-Mode Order]`, such as `D1,2 C1,2 S3`) is
  turned back into its single-ended ports, one per conductor; its
  `[Reference]` holds the single-ended ports' impedances, and a pair's
  two conductors must share one. A file with only some modes of a pair
  has lost their conversion and is refused (400), as are mixed-mode Y
  and Z.
- Notes, which do not stop the block: a kept port whose name ends in
  *mode 2* or above (a block port stands for one TEM-like wave), a fit
  past `error_limit`, a file that is not reciprocal, a run of ours that
  stopped before its energy decayed (from the file's `! Warning:`
  comment), and a multiport file in a 1D or 2D project, which takes
  one-port blocks only.
- 400 for a file that can't be read or has no passive fit, saying why.

A block used past its data's band warns, `block_band`, naming the band
and the frequencies of interest it misses.

In the GUI the Touchstone block's **Load file…** reads through this
request. A one-port with nothing to note is used at once; otherwise its
ports show, named, with the fit and the notes, to tick the ones to keep
(in 3D every port's first mode, in 1D and 2D one port). A multiport
block gets a placement per port, *Port 2 · out*, new ones a millimeter
apart along x until placed. A job's S-parameters view has **Use as a
block…** beside **Touchstone**: it takes the S shown, at the sweep point
shown and against the impedances the view refers to, asks which open
project to use, and makes a new element there with the file loaded.
See [the design](../design/result-blocks.md).

## Part models

A part its maker measured runs as the measurement: the project keeps
makers' Touchstone files and SPICE diode models by part number, and an
element whose `model` is a part number runs as that model in place of
its circuit.

```
PUT /api/projects/{id}/part-models/GRM1555C1H100JA01
{ "file_name": "GRM1555C1H100JA01.s2p", "content": "! …\n# GHz S MA R 50\n…" }
```

```json
{ "name": "C1", "position": …, "end": …, "model": "GRM1555C1H100JA01",
  "circuit": { "type": "rlc", "topology": "series", "capacitance": "pcb_c1" } }
```

- The server reads the file: version 1 or 2.0, 1 to 8 ports (a version
  1 file's by its extension, `.s3p`), S, Y or Z, in MA, DB or RI and any
  frequency unit. The project keeps the
  network and the file's name, not the file. A second file for a part
  number replaces the first. `GET …/part-models` lists them, each with
  the elements that name it; `DELETE …/part-models/{number}` removes
  one.
- A two-pad element is one impedance between its two ends. A one-port is that
  impedance. A two-port measured with the part in series (S₂₁ ≈ 1 − S₁₁)
  gives Z = 2Z₀(1 − S₂₁)/S₂₁; one measured in shunt to ground (S₂₁ ≈
  1 + S₁₁) gives Y = 2(1 − S₂₁)/(Z₀S₂₁), with a `shunt_model` warning,
  since the test fixture's ground path is in it. A two-port that is
  neither, within 0.05, is kept but not used: its `problem` says why, and
  `part_model_unusable` warns.
- The impedance is fitted as a [Touchstone block](#touchstone-blocks)
  (order up to 10, error 0.01), and the model lists the element as a
  `touchstone` circuit with its `block_fit`.
- **A SPICE diode model** comes as a library's text: content with a
  `.model <name> D(…)` line is read as one, the model named by the part
  number (case ignored), else the only one. `+` continues a line; `*`
  and `;` start comments; values take SPICE's suffixes (`p`, `n`, `u`,
  `m`, `k`, `meg`). It gives a [diode](#diodes) element the parameters
  it has (`is`, `n`, `rs`, `cjo`, `vj`, `m`, `fc`, `tt`, `bv`, `ibv`),
  each in place of the element's own; the rest stay the element's (bias,
  temperature, `shunt_conductance`, `parallel_capacitance`). Those it has
  that the diode doesn't model (`eg`, `xti`, …) are listed as `dropped`.
  On an element that is no diode it isn't used, and
  `part_model_unusable` warns.
- A measured network on a diode makes it the linear block it was
  measured as, at the bias it was measured at: `diode_linearized` warns.
- The circuit stays as the stand-in: an element whose part number has
  no model, or an unusable one, runs as its circuit. A board's parts
  that run so are listed in an `ideal_parts` warning on the board (a
  diode only when it has none of SPICE's parameters of its own); any
  other element naming a model the project doesn't have gets its own.
- `model_band` warns of a model whose data don't cover the frequencies
  of interest; past them the fit is extrapolated.
- A sweep or optimization varying a parameter in the circuit of an
  element that runs as a model changes nothing there:
  `model_ignores_value` warns on the element.
- **Pads**: a network for a board's part of more than two pads takes
  `pads`, the pad of each port in the file's order, and `reference`,
  the pad they are measured against; without `reference`, the part's
  pad on a net whose name holds `GND`. Every part of that number then
  becomes a [multiport block](#multiport-blocks), each port from its
  pad to the reference (see [boards](geometry.md#kicad-boards)). `PATCH
  …/part-models/{number}` with `pads` or `reference` changes them
  alone.
- **Named states**: a part with settings, as an RF switch, has a file
  per state. `PUT …/part-models/{number}/states/{name}` keeps a file as
  that state, the first making the model; every state has the first's
  ports and shares its pads. `DELETE …/states/{name}` removes one, the
  last the model. A model has its plain file or states, not both. An
  element picks its state by `state` (`"RF2"`); one without, or naming a
  state the model lacks, runs the first, with a `part_model_state`
  warning.
- In the GUI, a board's panel lists its parts with their part numbers
  and models: a part number is typed there, a file picked for it, or
  several files picked at once, each matched to the part number its
  name is. A part of more pads gets a choice of pad per port, the
  reference pad and a state. See [the
  design](../design/board-part-models.md).

## Circuits

A `netlist` element is a circuit between its pin, node `1`, and its
ground, node `0`, as CST's SPICE circuit element is:

```json
{ "name": "matched", "position": { "z": "50" },
  "circuit": { "type": "netlist", "angle": "0", "pitch": "1", "components": [
    { "type": "resistor", "name": "R1", "nodes": ["1", "2"], "value": "50" },
    { "type": "inductor", "name": "L1", "nodes": ["2", "0"], "value": "10" },
    { "type": "inductor", "name": "L2", "nodes": ["3", "0"], "value": "10" },
    { "type": "coupling", "name": "K1", "inductors": ["L1", "L2"], "value": "0.5" },
    { "type": "resistor", "name": "R2", "nodes": ["3", "0"], "value": "50" } ] } }
```

| `type` | Fields | `value` |
| --- | --- | --- |
| `resistor`, `inductor`, `capacitor` | `nodes` | in the project's units, positive |
| `coupling` | `inductors`, two names | k, 0 to below 1 |
| `voltage_source` | `nodes` | V(first) − V(second), V |
| `current_source` | `nodes` | A through it, first node to second |
| `vcvs` | `nodes`, `controls` | gain: V = gain · V(controls) |
| `vccs` | `nodes`, `controls` | transconductance, S |
| `cccs` | `nodes`, `control`, a voltage source | gain on its current |
| `ccvs` | `nodes`, `control`, a voltage source | transresistance, Ω |
| `diode` | `nodes` (anode, cathode), `parameters` | none |

- **Nodes** are names. Currents flow through a component from its first
  node to its second, as in SPICE; a voltage source's current flows
  through it from + to −.
- A **diode**'s `parameters` are the diode element's by name
  (`saturation_current`, `series_resistance`, …, `parallel_capacitance`);
  absent ones take SPICE's defaults. A given series resistance must stay
  positive.
- **Values** are expressions and may vary in time. `angle` and `pitch` are
  constant: in 1D the element is a square array of the circuit of period
  `pitch`, each copy seeing V₁ − V₀ = E·pitch along `angle` and carrying
  J·pitch. A circuit across the run's polarization is idle.
- Names must be unique, every component needs its nodes apart, a coupling
  joins two inductors, a current-controlled source names a voltage
  source, control nodes must join something, and a component must reach
  node `1` (400). A circuit with no unique solution fails the run.
- A run starts from the circuit's **DC operating point** with the pin
  shorted, as the field is at rest, so a bias network holds its bias from
  the start.
- A circuit with a diode or a source makes runs nonlinear, so they cannot
  be [combined](../jobs.md#combining-runs).
- Solvers need the `circuits` capability. In the GUI the **Circuit** kind
  edits the components; turning an RLC element into one keeps its parts.
  See [the design](../design/circuits.md).

## Results

The [energy balance](outputs.md#energy-balance) lists the elements beside
the materials, and its totals count them: their resistances in `absorbed`,
the energy their inductances and capacitances hold in `stored`, and what
their time variation did in `modulation`. A diode's junction and series
resistance count in `absorbed`, the energy its junction charge holds in
`stored`. A Touchstone block counts what its C does not hold as
`absorbed`, so its books close once it has let go. A circuit counts the
deviation from its operating point: what its resistors and junctions turn
to heat in `absorbed`, the energy the deviation holds in `stored`, and
what its sources and time variation give in `modulation`.

## Editing

`/api/projects/{id}/elements` creates, lists, updates and deletes them, as
for the other collections. In the GUI, the geometry tree lists and edits
them, and the geometry view draws each as a marker at its z.
