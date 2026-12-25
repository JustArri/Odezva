# The model and its issues

`POST /api/projects/{id}/model/update` evaluates the whole project and
returns the **model**: everything in SI units, plus the issues that would
stop a run. `GET /api/projects/{id}/model` returns the last one.

A project opens, or is created, with its model built. Edits after that
only mark it out of date (`dirty`) until the next update.

The model contains:

- the frequencies of interest in Hz,
- the domain with its boundaries and extent in meters,
- the materials something uses, with their evaluated properties, or which
  variables they vary with, and their loss tangents' Debye terms,
- every object with its evaluated shape,
- the signals excitations use, with their bands,
- excitations, outputs (S-parameters always with their resolved ports) and
  setups (always with their resolved excitations),
- `issues`: problems that stop every run,
- `setup_issues`: one entry per setup with its own problems,
- `warnings`: what runs but may not give what you expect.

A setup can run when `issues` is empty and so is its entry in
`setup_issues`. Warnings never stop a run.

### Setups that leave entities out

The model is the whole project's. A setup that
[leaves entities out](setups.md#leaving-entities-out) runs on a model
without them, so it is checked on that model: its entry in `setup_issues`
also has `model_issues`, that model's general issues, which **replace**
`issues` for this setup.

```json
"setup_issues": [
  { "setup": 0, "issues": [] },
  { "setup": 1, "issues": [], "model_issues": [] }
]
```

Setup 1 can run here even when `issues` names an object it leaves out.
A setup can run when its `issues` are empty and so are its `model_issues`,
or `issues` when it has none. Warnings stay the whole project's. The
editor builds one such model per distinct list at each update.

## Issues

Every issue is machine-readable, so scripts and agents can fix a project
before running it:

```json
{
  "target": { "kind": "object", "id": 2 },
  "field": "max.z",
  "code": "invalid_interval",
  "message": "…"
}
```

`target` is the frequencies of interest, the domain, or a material, geometry node, element, signal,
excitation, output or setup with its id. `field` names the field when there is one (such as
`epsilon_r`, `boundaries.z_min` or `excitations`).

| Code | Meaning |
|---|---|
| `variable_not_allowed` | A field depends on `$t`, `$x`, `$y` or `$z` where it may not |
| `unevaluable` | A field has no value: a syntax error, an unknown parameter, a cycle, a numerical error |
| `invalid_interval` | A start that is not before its end |
| `out_of_range` | A value outside its allowed range, such as a negative frequency |
| `overlap` | Two elements in the same place |
| `invalid_shape` | A polygon whose edges cross or that has no area, or a ring whose inner radius is not below its outer |
| `empty_domain` | No enabled objects (or none a setup keeps), so the domain has no size |
| `boundary_mismatch` | Boundaries that do not fit: one periodic face alone, a port or incoming plane wave on a face that is not open |
| `port_conflict` | Two ports on one face with the same polarization |
| `dimension_mismatch` | Something the dimension does not have, such as a z component in 1D, or a material using `$x` in 1D |
| `outside_domain` | A position outside the domain's extent |
| `invalid_reference` | A reference to the wrong kind of entity or to none: S-parameters of a non-port, a setup with no excitations, a port an S-parameter output needs but the setup does not excite |
| `conflict` | Two things that cannot be used together, such as a [loss tangent](materials.md#loss-tangent) and dispersion terms on the same side |
| `unsupported` | Something the setup's solver cannot do |
| `invalid_setting` | A setting the setup's solver does not have, or a value of the wrong kind |
| `missing_material` | An object or boolean that fills nothing: it has no material and is not inside a boolean that gives one |
| `unplaceable` | A point that cannot be placed: its [anchor](geometry.md#anchors) names a feature the shape does not have, a transform turns a box or a port's face off the axes, or a gap's faces do not face each other |

## Warnings

Warnings have the same shape as issues.

| Code | Meaning |
|---|---|
| `band_not_covered` | A signal whose [band](signals.md) does not cover the frequencies of interest: outside it, spectral results are divided by a spectrum more than 20 dB below its peak and may be noisy. Signals whose band is not analyzed (expressions) are not checked |
| `sidebands_overlap` | A [conversion](outputs.md#conversion) whose modulation frequency is not above the band of a signal an excitation uses: the orders overlap, so one run mixes them |
| `color_out_of_range` | A constant [preview color](materials.md#preview-color) channel outside 0 to 1: it is drawn clamped. Hue wraps instead, so it is never out of range |
| `unused_material` | An operand of a [boolean](geometry.md#booleans) has a material, which the boolean's replaces |
| `empty_boolean` | A boolean with nothing to combine, or nothing left to subtract from, or an [offset](geometry.md#offset-and-shell) that shrinks its child to nothing: it fills nothing |
| `clearance` | Copper of two nets on one layer of a [drawn board](geometry.md#drawn-boards) that touches (a short) or comes closer than the board's clearance |
| `past_outline` | Copper of a [drawn board](geometry.md#drawn-boards) that reaches past its outline, which a made board cuts off |
| `thick_wall` | A [shell](geometry.md#offset-and-shell) whose wall reaches through its whole child: it fills the child whole |

Problems with a material's preview color are always warnings, since colors never
affect a run: a channel that does not evaluate (`unevaluable`) or uses an axis
the project does not have (`dimension_mismatch`) is reported here, with
`field` set to `preview_color.r`, `preview_color.h`,
`preview_color.value`, … . A color that is not parametrized is drawn as a
constant, so the axes its channels use are not checked.

Only what is used is checked: a material no object uses, or a signal no
excitation uses, cannot block a run.
