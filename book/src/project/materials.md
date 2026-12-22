# Materials

The material library. Objects and the domain's background refer to
materials by id.

```
Material { name, preview_color, kind }

preview_color                 how views draw it; see Preview color

kind
├── pec                       perfect electric conductor
├── lossy_metal               a good conductor, by its surface impedance
│   ├── sigma                 conductivity, constant
│   └── mu_r                  relative permeability, constant
└── normal                    linear
    ├── epsilon_r             relative permittivity (ε∞ when dispersive,
    │                         the value at f with a loss tangent)
    ├── mu_r                  relative permeability (μ∞ when dispersive,
    │                         the value at f with a magnetic loss tangent)
    ├── sigma                 electric conductivity, conductivity unit (S/m)
    ├── sigma_m               magnetic conductivity, its unit (Ω/m)
    ├── electric_dispersion   list of dispersion terms
    ├── magnetic_dispersion   list of dispersion terms
    ├── loss_tangent?         { tan_delta, frequency }
    ├── magnetic_loss_tangent?  the same, for μ
    ├── anisotropy?           { x?, y?, z? }, each with any of the four
    │                         bulk properties
    ├── nonlinear?            { chi2?, chi3? } in SI, constants
    └── ferrite?              { bias: { x, y, z }, larmor_frequency,
                                magnetization_frequency, damping? }, constants
```

## Built-in materials

Every project has **Vacuum** (id 0, the default background) and **PEC**
(id 1). You can rename and recolor them, nothing else, and they cannot be
deleted.

## Normal materials

`epsilon_r` and `mu_r` must be positive, `sigma` and `sigma_m` not negative.

```json
{
  "name": "lossy glass",
  "preview_color": { "type": "rgb", "r": "0.306", "g": "0.475", "b": "0.655" },
  "kind": { "type": "normal", "epsilon_r": "4", "mu_r": "1", "sigma": "0.01", "sigma_m": "0" }
}
```

## Varying materials

The four bulk properties may use `$t`, `$x`, `$y` and `$z`, in project
units. This is how a material changes in time or across space:

| Example | Meaning |
|---|---|
| `epsilon_r = 1 + 3 * ($z - 30) / 10` | ε_r rising linearly across a 10 mm slab starting at 30 mm |
| `epsilon_r = 2 + sin(2 * PI * 0.5 * $t)` | ε_r oscillating at 0.5 GHz (t in ns) |
| `sigma = $t > 1 …` | (no comparisons yet; use smooth functions such as `tanh`) |

The value must stay in range everywhere and always (ε_r, μ_r positive,
σ, σ_m not negative). Since it depends on where and when, the model cannot
check it; the solver samples it and fails the job, naming the material,
place and time, if it leaves its range (see [1D FDTD](../solvers/fdtd-1d.md)).

A solver that does not handle varying materials reports an `unsupported`
issue for setups that use one.

## Preview color

`preview_color` is how views draw the material; no solver reads it. It is
one constant color unless it is **parametrized**: then it is written in
one of four models, each channel an expression that may vary.

```
preview_color (tagged by `type`)
├── rgb    { r, g, b, a? }             red, green, blue
├── hsv    { h, s, v, a? }             hue, saturation, value
├── hsl    { h, s, l, a? }             hue, saturation, lightness
└── scale  { value, scale, a? }        a value along a color scale
+ parametrized?                        false when left out
```

- Channels run from 0 to 1 and are drawn clamped. Hue `h` is an angle in
  degrees and wraps (480 is 120, green).
- `a` is the opacity, 1 when left out.
- `scale` is `viridis` or `magma` (perceptually uniform), `cool_warm`
  (blue through gray to red, for values either side of a middle) or `gray`;
  `value` 0 is its first color, 1 its last.
- A new material without a preview color gets an RGB one from a palette,
  as constants, not parametrized.

A **parametrized** color's channels may use `$t`, `$x`, `$y` and `$z`, like
the bulk properties, so the color can show how the material behaves. They
may also use the material's own bulk properties: `$eps_r`, `$mu_r`,
`$sigma` and `$sigma_m`, in project units. Each one stands for the
property's expression, so the color follows the property wherever and
whenever it varies:

```json
{ "epsilon_r": "1 + 3 * ($z - 30) / 10", … }
{ "preview_color": { "parametrized": true, "type": "scale", "value": "($eps_r - 1) / 3", "scale": "viridis" } }
```

A property variable is the bulk value, without dispersion terms or a loss
tangent. A material without the property, such as PEC, cannot use it: the
channel fails to evaluate, and the model warns about it.

A color that is **not parametrized** keeps its channels' expressions, but
is drawn as one color, each channel at its value with the variables at 0,
and the variables they use are not checked. Switching `parametrized` back
on brings the variation back.

A color's problems are [warnings](model.md#warnings), never issues: a
broken color does not stop a run. A material's `rgba` gives the color
drawn where it is not sampled, as bytes `{ r, g, b, a }`, with varying
channels at their preview values (the variables at 0).

### The material map

`GET /api/projects/{id}/model/map` samples the last built model: 512
points over the domain (padding included), the material at each and its
color. When a parametrized color depends on `$t`, the map has frames over
a preview span, by default 100 from 0 until the longest signal ends plus
one transit of the domain at c; `start` and `end` (in the project's time
unit) and `frames` (2 to 1000) choose others.

```
{ revision, grid: { z }, materials: [id, …], times?: [s, …],
  colors: base64 of RGBA bytes [times?, points, 4], warnings }
```

`warnings` lists varying channels that left 0 to 1 somewhere. The map is
409 until the model has been built with a domain, and 1D only for now.

The job service samples the project snapshot a job ran the same way, at
`GET /api/jobs/{job_id}/map`, with the span in the snapshot's time unit.

The GUI draws the map behind the geometry while the model is up to date,
with a time slider and the span when it has frames, and the job's map
behind field results, at the field's time. Its palette toggle (or
"Sampled colors" in results) draws one color per material instead.

## Dispersion

Dispersion terms add frequency-dependent susceptibilities to ε (electric) or
μ (magnetic). `epsilon_r` (`mu_r`) is then the value at infinite frequency.
Its frequencies are ordinary frequencies in the project's frequency unit
(not angular frequencies). A term's fields may vary in time and space, as
`epsilon_r` may ([time-varying dispersion](../design/time-varying-dispersion.md)):
a plasma switched on, a resonance tuned over time, a graded relaxation
time.

| Term | Fields | Susceptibility χ(f) |
|---|---|---|
| `debye` | `delta`, `relaxation_time` | Δ / (1 + j 2πf τ) |
| `lorentz` | `delta`, `resonance_frequency`, `damping` | Δ f₀² / (f₀² − f² + j f γ) |
| `drude` | `plasma_frequency`, `collision_frequency` | −f_p² / (f² − j f ν) |

So ε_r(f) = ε∞ + Σ χ(f). Relaxation times and resonance frequencies must
be positive; plasma, damping and collision frequencies not negative (a
plasma frequency of 0 is no plasma, so a plasma can switch on). A varying
term is checked where and when the solver samples it. (The exact sign conventions follow the time dependence
e^{jωt}.)

A gold-like Drude metal in GHz:

```json
{ "type": "normal", "epsilon_r": "1", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "electric_dispersion": [
    { "type": "drude", "plasma_frequency": "2.18e6", "collision_frequency": "6.5e3" }
  ] }
```

## Loss tangent

Datasheets give a dielectric as ε_r and tan δ at one frequency, such as
FR-4 at 4.4 and 0.02 at 1 GHz. `loss_tangent` takes them as they are:

```json
{ "type": "normal", "epsilon_r": "4.4", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "loss_tangent": { "tan_delta": "0.02", "frequency": "1" } }
```

- `epsilon_r` is then the real part of ε_r **at `frequency`** (in the
  project's frequency unit), and must be constant.
- `tan_delta` (not negative) and `frequency` (positive) are constants.
- No electric dispersion terms alongside: the model reports `conflict`.
- `sigma` still adds DC conduction.

The loss is wideband, not a conductivity that is right at one frequency
only. It follows the Djordjevic–Sarkar model, with tan δ nearly constant
three decades either side of `frequency`:

ε_r(f) = ε∞ + Δε / 6 · log₁₀((f₂ + j f) / (f₁ + j f)), f₁ = f₀ / 1000,
f₂ = 1000 f₀,

with ε∞ and Δε set so ε_r(f₀) has the given real part and loss tangent.
Over six decades ε∞ reaches zero near tan δ = 0.22, so a larger tan δ is
`out_of_range`.

Time-domain solvers run it as 12 Debye terms, two per decade, matched
exactly at f₀ and within 10⁻⁴ of the model over f₀/100 … 100 f₀. The model
lists them with each material as `loss_tangent_fit`:
`{ infinite, terms: [{ delta, relaxation_time }] }`, in SI, `infinite`
being ε∞. A loss tangent needs the `loss_tangent` [solver
capability](../solvers/capabilities.md), not `dispersion`: a
frequency-domain solver can evaluate the model itself.

### Magnetic loss tangent

`magnetic_loss_tangent` is the same on μ, for ferrites and absorbers given
as μ_r and tan δ_μ at one frequency:

```json
{ "type": "normal", "epsilon_r": "12", "mu_r": "50", "sigma": "0", "sigma_m": "0",
  "magnetic_loss_tangent": { "tan_delta": "0.05", "frequency": "1" } }
```

`mu_r` is then the real part at `frequency` and must be constant, no
magnetic dispersion terms may be alongside, and its Debye terms are
`magnetic_loss_tangent_fit`, with μ∞ as `infinite`. A material may have
both loss tangents. Issues name `mu_r` and `magnetic_loss_tangent`.

## Dispersion table

A measured material is given as ε_r at frequencies; `dispersion_table`
takes the data and fits it to poles solvers run:

```json
{ "type": "normal", "epsilon_r": "1", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "dispersion_table": {
    "points": [
      { "frequency": 1e9, "real": 4.32, "loss": 0.083 },
      { "frequency": 2e9, "real": 4.29, "loss": 0.081, "weight": 2 }
    ],
    "max_order": 6, "error_limit": 0.01 } }
```

- `points` are plain numbers in SI, by increasing frequency: `frequency`
  in Hz, `real` ε′ and `loss` ε″ (ε = ε′ − jε″, positive for loss), and
  `weight`, 0 or more, 1 by default, how much the point's error counts.
  At least two, at most 10 000.
- The fit is ε∞ + Σ rₖ/(j2πf − pₖ), poles real or in conjugate pairs,
  losing energy at every frequency. The lowest order whose weighted RMS
  error |ε_fit − ε| is within `error_limit` (0.01) is used, up to
  `max_order` (6, at most 30), counting a pair twice; past that, the best
  found.
- The fit replaces `epsilon_r`, which is then unused. `sigma` still adds
  conduction, so leave DC conduction out of the data.
- No electric dispersion terms or loss tangent alongside: `conflict`. A
  table that cannot be fitted is `out_of_range` and says why.

The model lists the fit with the material as `dispersion_table_fit`:
`{ infinite, poles: [{ pole, residue }], order, error }`, poles and
residues complex in rad/s, a complex pole standing for its pair.
`magnetic_dispersion_table` is the same on μ_r, its fit
`magnetic_dispersion_table_fit`. Both need the `dispersion_tables`
[capability](../solvers/capabilities.md). In the GUI, **Load file…** reads
CST's text format: per line the frequency in the project's unit, ε′, ε″
or tan δ, and optionally a weight. See [the design](../design/dispersion-tables.md).

## Anisotropy

`anisotropy` gives values along `x`, `y` and `z` that replace the bulk
ones there: a diagonal tensor, for a crystal with its axes along the
coordinates. Each axis may give any of `epsilon_r`, `mu_r`, `sigma` and
`sigma_m`; one left out is the bulk value.

```json
{ "type": "normal", "epsilon_r": "2.2", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "anisotropy": { "x": { "epsilon_r": "2.2" }, "y": { "epsilon_r": "2.5", "sigma": "0.01" } } }
```

E along an axis sees that axis's `epsilon_r` and `sigma`, H along it its
`mu_r` and `sigma_m`. Dispersion terms and loss tangents stay isotropic,
and the response below shows the bulk values. Issues name the field as
`anisotropy.y.epsilon_r`. See [the design](../design/anisotropic-materials.md).

## Response

`GET /api/projects/{id}/materials/{material_id}/response` gives a
material's ε_r and μ_r over frequency as solvers run them: in Hz, complex
with ε = ε′ − jε″, dispersion terms or the loss tangent's Debye fit, and
conductivity included. With a loss tangent it adds `epsilon_r_model` (or
`mu_r_model`), the Djordjevic–Sarkar curve the fit stands for, and
`targets`, the values given at its frequency. With a dispersion table it
runs the fit and adds `tables`: the table's frequencies and values, σ
added, with the fit's order and error. It reads the project as it is now,
edits not yet in the model included.

```text
GET /api/projects/{id}/materials/2/response?start=0.01&end=100&points=301
```

`start` and `end` are in the project's frequency unit, by default the
frequencies of interest; `points` is 2 to 2000 (201); `spacing` is `log`
or `linear`, `log` by default over a decade or more. A side whose
properties vary in space or time has no curve, and `warnings` says why.
PEC is refused. The GUI draws it as the material's **Response**: real
parts and loss (tan δ or the imaginary part), the fit solid, the model
dashed, the given values as markers. See [the design](../design/dispersion-plots.md).

## Nonlinear

`nonlinear` adds an instantaneous polarization ε₀(χ⁽²⁾E² + χ⁽³⁾E³) along E:
`chi2` in m/V, `chi3` in m²/V², SI whatever the project's units, and
constant.

```json
{ "type": "normal", "epsilon_r": "2.2", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "nonlinear": { "chi2": "1e-12", "chi3": "2e-22" } }
```

A model with one is nonlinear: its runs are not combined linearly or
extrapolated, and energy balances hold over the whole run only. Solvers
need the `nonlinear_materials` [capability](../solvers/capabilities.md).
See [the design](../design/nonlinear-materials.md).

## Ferrite

`ferrite` makes the material a ferrite saturated by a static field along
`bias`: its permeability across the bias is the Polder tensor, and
`mu_r` stays the value along it (μ∞, usually 1). For a bias along z,
with time as e^{jωt}, Ω = ω₀ + jωα, ω₀ = 2π `larmor_frequency` and
ω_m = 2π `magnetization_frequency`:

```text
      ⎡ μ    jκ   0  ⎤
μ_r = ⎢ −jκ  μ    0  ⎥ ,   μ = mu_r + ω_m Ω / (Ω² − ω²),   κ = ω ω_m / (Ω² − ω²)
      ⎣ 0    0   mu_r⎦
```

```json
{ "type": "normal", "epsilon_r": "15", "mu_r": "1", "sigma": "0", "sigma_m": "0",
  "ferrite": { "bias": { "x": "0", "y": "0", "z": "1" },
               "larmor_frequency": "1", "magnetization_frequency": "5",
               "damping": "0.001" } }
```

| Field | Meaning |
|---|---|
| `bias` | The static field's direction, any length but not zero; reversing it reverses the ferrite's sense |
| `larmor_frequency` | f₀ = γμ₀H₀/2π, frequency unit: the precession in the static field H₀ *inside* the ferrite, about 2.8 MHz per oersted (35.2 kHz per A/m) for g = 2 |
| `magnetization_frequency` | f_m = γμ₀M_s/2π, frequency unit: about 2.8 MHz per gauss of 4πM_s, as data sheets give it (1780 G is 5.0 GHz) |
| `damping` | Gilbert's α, absent 0: γμ₀ΔH/2ω at the frequency where the linewidth ΔH was measured, or ΔH[Oe]·1.4 MHz / f |

- The fields are constants. The static field inside is the applied
  field less the demagnetizing field, which depends on the shape: for a
  thin disk biased across it, H₀ = H_applied − 4πM_s.
- `mu_r` must be constant, and a ferrite takes no magnetic dispersion
  terms, magnetic loss tangent or table, nor an anisotropic `mu_r` or
  `sigma_m` (`conflict`); its damping is its magnetic loss. `epsilon_r`
  and the electric side take anything.
- 3D only (`dimension_mismatch` otherwise). Solvers need the `ferrites`
  [capability](../solvers/capabilities.md); the 3D FDTD on the CPU has
  it. See [the design](../design/ferrites.md).

## Lossy metal

A good conductor whose inside is not solved: solvers take its surface
impedance Z_s = √(jωμ/σ) at its faces, so it needs no mesh to resolve the
skin depth.

```json
{ "type": "lossy_metal", "sigma": "5.8e7", "mu_r": "1" }
```

`sigma` is positive and `mu_r` positive, both constants. The model holds
only for metal thicker than a few skin depths δ = √(2/(ωμσ)) and for
σ ≫ ωε₀; otherwise use a normal material with `sigma`. Its preview color
may use `$sigma` and `$mu_r`. It has no bulk response, so the response
below is refused for it, as for PEC. Solvers need the `lossy_metal`
[capability](../solvers/capabilities.md). See
[the design](../design/lossy-metal.md).

## Rules

- The model includes, and checks, only the materials something uses, so a
  half-finished material in the library does not block a run.
- Deleting a material that an object or the domain uses is refused (409),
  with the list of users.
- Changing a material's kind to one with the same fields keeps their
  expressions; a different kind replaces them.
