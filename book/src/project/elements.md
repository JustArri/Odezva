# Lumped elements

A lumped element is a circuit at one place in the domain: a resistor, an
inductor and a capacitor, in series or in parallel (`elements` in projects
and models). Elements hold no material and fill no volume.

```
Element { name, position, circuit }

position: Point                 { z } in 1D

circuit
└── rlc { topology, resistance?, inductance?, capacitance? }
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
- **Values**: `resistance` in Ω, `inductance` and `capacitance` in the
  project's [inductance and capacitance units](expressions.md#units) (nH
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

## Results

The [energy balance](outputs.md#energy-balance) lists the elements beside
the materials, and its totals count them: their resistances in `absorbed`,
the energy their inductances and capacitances hold in `stored`, and what
their time variation did in `modulation`.

## Editing

`/api/projects/{id}/elements` creates, lists, updates and deletes them, as
for the other collections. In the GUI, the **Elements** section edits
them, and the geometry view draws each as a marker at its z.
