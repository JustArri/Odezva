# Lumped elements

A lumped element is a circuit at one place in the domain: a resistor, an
inductor and a capacitor, in series or in parallel, or a diode (`elements`
in projects and models). Elements hold no material and fill no volume.

```
Element { name, position, circuit }

position: Point                 { z } in 1D

circuit
├── rlc   { topology, resistance?, inductance?, capacitance? }
└── diode { angle, pitch, saturation_current?, emission_coefficient?,
            series_resistance?, junction_capacitance?, junction_potential?,
            grading_coefficient?, depletion_coefficient?, transit_time?,
            breakdown_voltage?, breakdown_current? }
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
  position on or outside it is `outside_domain`. Two elements at the same
  place are an `overlap`.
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

## Results

The [energy balance](outputs.md#energy-balance) lists the elements beside
the materials, and its totals count them: their resistances in `absorbed`,
the energy their inductances and capacitances hold in `stored`, and what
their time variation did in `modulation`. A diode's junction and series
resistance count in `absorbed`, the energy its junction charge holds in
`stored`.

## Editing

`/api/projects/{id}/elements` creates, lists, updates and deletes them, as
for the other collections. In the GUI, the **Elements** section edits
them, and the geometry view draws each as a marker at its z.
