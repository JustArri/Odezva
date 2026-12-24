# Units and expressions

## Units

| Quantity | Units |
|---|---|
| Length | m, cm, mm, µm (`um`), nm |
| Frequency | Hz, kHz, MHz, GHz, THz |
| Time | s, ms, µs (`us`), ns, ps, fs |
| Inductance | H, mH, µH (`uH`), nH, pH |
| Capacitance | F, mF, µF (`uF`), nF, pF, fF |
| Resistance (and impedance) | MΩ (`MOhm`), kΩ (`kOhm`), Ω (`Ohm`), mΩ (`mOhm`) |
| Voltage | kV, V, mV, µV (`uV`) |
| Current | A, mA, µA (`uA`), nA, pA, fA |
| Conductance | kS, S, mS, µS (`uS`), nS, pS |
| Conductivity | MS/m, kS/m, S/m, mS/m, µS/m (`uS/m`) |
| Magnetic conductivity | MΩ/m (`MOhm/m`), kΩ/m, Ω/m (`Ohm/m`), mΩ/m |
| Electric field | MV/m, kV/m, V/m, mV/m, µV/m (`uV/m`) |

```json
"units": { "length": "mm", "frequency": "GHz", "time": "ns",
           "inductance": "nH", "capacitance": "pF", "resistance": "Ohm",
           "voltage": "V", "current": "A", "conductivity": "S/m",
           "magnetic_conductivity": "Ohm/m", "electric_field": "V/m",
           "conductance": "S" }
```

New projects use **mm, GHz, ns, nH, pF, Ω, V, A, S, S/m, Ω/m and V/m**;
files without any of the units after time load with these. Every number you write is in these
units: `w = 2` means 2 mm when the length unit is mm. Solvers and results
use SI units only; the model converts.

There are two ways to change a unit:

- `PUT /api/projects/{id}/units` keeps every field as written, so its meaning
  changes: a 2 mm object becomes 2 cm when you switch to cm.
- `POST /api/projects/{id}/units/rescale` rewrites every field so it keeps its
  value. This is what the GUI does unless you clear **Keep values when a unit
  changes**. A number is converted, so `2` mm becomes `0.2` cm. An expression
  keeps its text and gets a factor around it: `w + 2` becomes
  `(w + 2) * 0.1`. Any `$x`, `$y`, `$z` and `$t` in it are kept in the old
  units, so `$z` becomes `($z * 10)`. Rescaling back restores the text.

```text
POST /api/projects/{id}/units/rescale
{ "units": { "length": "cm", "frequency": "GHz", "time": "ns" },
  "setting_quantities": { "fdtd_1d": { "min_cell_size": "length", "duration": "time" } } }
→ { "unscaled": [] }
```

Parameters are not rewritten, since they have no quantity. A parameter
used as a length keeps its number, and the factor around the expression
that uses it keeps the value. Setup settings belong to solvers, and only
the solver knows their quantities. Pass these as `setting_quantities`,
taken from the job service's `/api/solvers`; the GUI does this for you. A
setting left out keeps its text and is listed in `unscaled`.

Relative permittivity and permeability and the other dimensionless
values have no unit, angles are in degrees and temperatures in kelvins. The resistance unit holds
for every resistance and impedance: RLC resistances, a diode's R<sub>S</sub>
and port impedances. The electric field unit holds for plane-wave
amplitudes.

## Expressions

Every numeric field is an expression, so any value can depend on
[parameters](parameters.md). The API takes the source as a string and
returns `{ "expression": "2*w", "value": … }`.

| Syntax | Meaning |
|---|---|
| `1.5`, `2e-3` | numbers |
| `+ - * /` | arithmetic |
| `^` | power |
| `( )` | grouping |
| `w`, `slab_width` | a parameter |
| `$t`, `$x`, `$y`, `$z` | application variables (see below) |
| `$i`, `$j`, `$k`, `$n` | copy indices (see below) |
| `sin(x)` | a function call |

**Functions:** `abs`, `sqrt`, `cbrt`, `exp`, `exp2`, `ln`, `log2`, `log10`,
`sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `sinh`, `cosh`, `tanh`,
`asinh`, `acosh`, `atanh`, `floor`, `ceil`, `round`, `trunc`, `fract`,
`signum`, and with two arguments `atan2`, `hypot`, `min`, `max`, `pow` and
`log(x, base)`. `interp(x, t.key, t.value)` and `spline(x, t.key, t.value)`
look a value up in a [table](parameters.md#tables).

**Board line functions** give a printed line's impedance in Ω for its
sizes, or its width for an impedance, closed-form as KiCad's calculator
does. Sizes are in any one length unit, the project's as a rule: they
enter as ratios. `t`, the copper's thickness, may be left out, which is
0.

| Function | Gives |
|---|---|
| `microstrip_z(w, h, er, t?)`, `microstrip_w(z0, h, er, t?)` | a microstrip `h` over its ground (Hammerstad and Jensen) |
| `eps_eff_microstrip(w, h, er, t?)` | its effective εr |
| `cpw_z(w, gap, h, er, t?)`, `cpw_w(z0, gap, h, er, t?)` | a coplanar waveguide, `gap` to the grounds beside it, on a substrate `h` thick with no ground below (conformal mapping) |
| `cpwg_z(…)`, `cpwg_w(…)`, `eps_eff_cpw(…)`, `eps_eff_cpwg(…)` | the same with a ground `h` below (grounded CPW), and their effective εr |
| `stripline_z(w, b, er, t?)`, `stripline_w(z0, b, er, t?)` | a stripline centered between grounds `b` apart (Wheeler) |
| `stripline_offset_z(w, h1, h2, er, t?)`, `stripline_offset_w(z0, h1, h2, er, t?)` | one `h1` from a ground and `h2` from the other |
| `coupled_microstrip_z_odd(w, s, h, er)`, `…_z_even(…)`, `coupled_microstrip_w(z_diff, s, h, er)` | an edge-coupled microstrip pair `s` apart: its odd and even impedances, or its width for a differential impedance, twice the odd one (Garg and Bahl) |
| `coupled_stripline_z_odd(w, s, b, er)`, `…_z_even(…)`, `coupled_stripline_w(z_diff, s, b, er)` | the same for a centered stripline pair (Cohn) |

A width follows the substrate: `microstrip_w(50, pcb_h, pcb_er)` changes
as a sweep or an optimizer changes `pcb_h`. Sizes that are not positive,
εr below 1 or an impedance no width gives are an error. The run then
says what the line really is: these are a starting point, good to a few
percent.

**Constants** (SI values): `PI`, `TAU`, `E`, `C_0` (speed of light, m/s),
`EPSILON_0` (F/m), `MU_0` (H/m) and `Z_0` (vacuum impedance, Ω).

Constants are in SI units while your expressions are in project units, so
mind the conversion: a wavelength in mm at 5 GHz is `C_0 / 5e9 * 1000`.

## Values

An evaluated field reports one of:

- a **value**: a constant number,
- **varying**: it depends on application variables (and which ones), so it
  only has a value at a given place or time,
- an **error**: a syntax error, an unknown parameter, a cycle between
  parameters, a numerical error (such as a division by zero), or a variable
  this field may not use.

## Application variables

`$x`, `$y`, `$z` (position, in the length unit) and `$t` (time, in the time
unit) make a value vary. Fields are **constant by default**; only these may
vary:

| Field | Allowed variables |
|---|---|
| Material properties ε_r, μ_r, σ, σ_m | `$t`, and the coordinates of the project's axes (`$z` in 1D) |
| Expression signal waveform | `$t` |
| Lumped element values | `$t`, and the copy indices |
| Geometry: shapes, transforms, points | the copy indices |
| Everything else | none |

So geometry, padding, frequencies, dispersion parameters, positions and
setup settings are constant. A field can break the rule directly (`end = 2 +
$t`, rejected when you enter it) or through a parameter (`end = w`, and
later `w` becomes `1 + $x`). The second case is accepted as an edit, since
the parameter is fine on its own, but the field then reports the error
`variable_not_allowed` and the model lists it as an issue.

## Copy indices

Inside a [copy node](geometry.md#copies), `$i`, `$j` and `$k` are a
copy's place along the first, second and third step of the nearest array
around it, and `$n` its number in the nearest mirror, polar or symmetric
node, all from 0. They make copies differ: a bar `1 + 0.5 * $i` long
grows along a row, a load `0.2 + 0.05 * $i` pF grades a phase-gradient
surface, and `C(t − $i τ)` delays each load's modulation by its place.

- An inner node hides an outer one of its kind: in an array of arrays,
  `$i` is the inner array's. A mirror inside an array leaves `$i` the
  array's.
- They may be used in geometry fields (shapes, transforms, points), in
  lumped elements' values and in simultaneous drives' amplitudes, delays
  and phases, there with the indices of the copy of the excitation driven
  ([setups](setups.md#solving-excitations-together)), directly or
  through parameters. A copy node's own fields may not use them, as its
  copies are made from them.
- A field shows the value of copy 0, as **varying** with the indices it
  uses; the model has each copy's own value. Outside any copy node that
  sets it, an index is 0, with a warning.
- Each copy is evaluated once, when the model is built: for a solver, a
  graded value is as constant as any other, and a load varying in time
  compiles one program per copy with its indices as constants.

## Value ranges

Many fields have an allowed range, checked by the model on constant values:
lengths of padding not negative, frequencies positive, ε_r and μ_r
positive, conductivities not negative, and so on. A value outside its range
is an `out_of_range` issue.
