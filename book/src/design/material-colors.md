# Material colours

Status: agreed (2026-12-15). Slices 1 (colour models and fields, warnings,
the model's colours, previews, the materials editor) and 2 (the material
map in 1D, drawn in the geometry view) are implemented; 2D and 3D are not.

A material's colour is one fixed RGB value today, and the geometry view
fills each object with it, from the live project. A material whose ε_r
rises across a slab, or whose σ switches on at 2 ns, looks the same as a
constant one. This design makes the colour **expressions, like the
material's properties**, so that a material can show its own behaviour: a
graded slab drawn as a gradient, a switching one changing colour over time.
The model update samples them, and the views draw what it sampled.

## The colour is expressions, in a colour model

```
Material { name, color, kind }

color (tagged by `type`)
├── rgb    { r, g, b, a? }
├── hsv    { h, s, v, a? }
├── hsl    { h, s, l, a? }
└── scale  { value, scale, a? }    scale: viridis, magma, cool_warm, grey
```

- Each channel is an ordinary expression field: written as text, owned by
  the material, evaluated by the Engine, with a field status in the API.
- Channels run from **0 to 1** and are clamped, except **hue**, an angle in
  degrees (radians in the model, like every angle) that wraps. The opacity
  `a` defaults to 1.
- The models are there so that one expression can animate what matters:
  hue around the wheel in HSV or HSL, or a quantity along a colour scale.
  A scale takes one value, so a colour that shows a property is
  `{ "type": "scale", "value": "u" }` with `u` the parameter the property
  uses.
- Channels may use **`$t`, `$x`, `$y` and `$z`**, in project units, the
  same as the bulk properties. The table of allowed variables in
  [Constant fields](project-model.md#constant-fields) gains a row. An axis
  the project does not have is `dimension_mismatch`, as for properties.
- **The editor converts** every model to RGBA bytes, so every client draws
  the same: `MaterialInfo.preview` (varying channels at their preview
  values) and the material map's samples.
- A colour that uses no variable is **constant** and is drawn as a plain
  fill, as today. The common case costs nothing.
- New materials still get a palette colour, as RGB constants. Built-in
  materials keep being recolourable, and may vary too.

```json
{
  "name": "graded glass",
  "color": { "type": "hsv", "h": "240 - 240 * ($z - 30) / 10", "s": "0.7", "v": "0.9" },
  "kind": { "type": "normal", "epsilon_r": "1 + 3 * ($z - 30) / 10", "mu_r": "1", "sigma": "0", "sigma_m": "0" }
}
```

Colour expressions see parameters and the variables, not the material's
own properties: a colour that follows ε_r repeats its formula, usually
through a shared parameter. Property variables (`$eps_r`, …) may come
later (see Later).

### Colour never stops a run

The colour is for people, not solvers:

- Its problems are **model warnings**, never issues: an expression that
  does not evaluate, a variable the field may not use, a constant value
  outside 0 to 1 (`color_out_of_range`). A project with a broken colour
  still runs.
- Text that does not parse is accepted, as for every field, and reported
  in the channel's value and as an `unevaluable` warning.
- Solvers ignore colours. They travel in the job's project snapshot like
  names do, and no solver compiles them into its expression runtime.

## The model

`ModelMaterial` gains `color`, the colour with `ExpressionValue`s: a
constant colour as its values, a varying one with its preview values and
its variables. That is enough to draw constant colours and to know which
materials vary, in space, in time or both.

The sampled colours are **not** in the model: in 2D they are megabytes,
and most clients never draw them. They are a separate resource of the
model, the **material map**.

## The material map

What the solver will see, coloured: for each sample point of the domain,
the material there and its colour, at each preview time.

```
GET /api/projects/{id}/model/map?start=&end=     start and end in project time units, optional

MaterialMap {
    revision,              the model revision it was sampled from
    grid,                  as in results: the sample positions along each active axis, m
    materials,             material ids, [grid]
    times?,                s; present only when a colour in use depends on $t
    colors,                RGBA bytes, base64, [times?, grid, 4]
    warnings,              colour values clamped, with the material and where
}
```

- **Built from the model**, at its revision, so it is current exactly when
  the model is. It is computed on each request: in 1D that takes
  milliseconds. 2D may need a cache per revision and span. A project whose
  model was never built, or whose domain has no extent, has no map (409);
  a span that is empty is 400, a project that is not 1D 422 for now.
- **The whole domain, not each object**: the background, padding and
  disabled objects resolve as the solvers' meshers resolve them, so the
  view shows what will be simulated, not what the outlines suggest.
  Overlapping objects are already an issue; the map draws the later one.
- **Sample points** are the centres of a uniform grid over the domain's
  extent, padding included, fixed by the editor per dimension:

  | Dimension | Grid | Frames |
  |---|---|---|
  | 1D | 512 along z | up to 100 |
  | 2D | 256 along the longer axis, in proportion along the other | as many as fit 4 M samples, up to 100 |
  | 3D | 64 along the longer axis (later) | as 2D |

  Arrays index axes in x, y, z order, skipping inactive ones, like
  results. A grid finer than a thin layer can miss it; the views draw
  objects' outlines on top, so a missed layer is still visible.
- **Times**, only when a colour in use depends on `$t`: evenly from `start`
  to `end`. Without them, the span defaults to 0 until the longest signal
  ends plus one transit of the domain at c: about as long as a run with
  the signal lasts. The span is a view setting, not saved in the project.
- **Evaluation** uses the `ExpressionRuntime`, as solvers sample materials:
  one runtime over the map's points for the varying channels of the
  materials in use, evaluated once per frame.
- Scripts can read it too, which helps an agent check that a varying
  material was written as meant, without running a job.

## The views

### 1D and 2D

The map is drawn as **an image behind the geometry**:

- 1D: one row of 512 pixels stretched along the domain bar, smoothed.
- 2D: the image over the domain's rectangle.
- Object outlines, names, handles, ports, probes and selection stay vector
  on top, so editing works as today. Fills move from the objects to the
  image.
- The frame shown is picked by a **time slider**, present only when the map
  has times, with play and speed like the field-series playback, the time
  in project units, and the span's start and end as two fields beside it.
  Only frames are swapped while playing, so playback is smooth.

### While edits are not in the model

The map belongs to the model, so after an edit it is stale. Until the next
update, the view draws as today: each object filled with its material's
colour, a varying one at its preview value, from the live project. This
keeps editing responsive and makes the update's effect visible: the
gradients and the slider appear when the model is updated.

### 3D

The same map, as a 3D texture sampled by the renderer (or colours at the
mesh's vertices). Nothing in the format changes; 3D only lowers the
resolution.

### Elsewhere

- **Materials editor:** a colour picker (it writes RGB constants), a model
  picker (switching starts from a constant that looks the same) and the
  model's channels; a scale picker for `scale`. The swatch shows the
  preview colour.
- **Results:** the geometry drawn behind fields keeps the constant or
  preview colours for now.

## Format and API

- Saved files store the four channels as expression ids, like every field.
  Formats stay at version 1 with no migration before the first release:
  files written before this change, with byte colours, can no longer be
  read.
- `MaterialInput.color` and `MaterialPatch.color` take a colour with
  expression strings; `MaterialInfo.color` gives each channel's source and
  status, like other material fields, and `MaterialInfo.preview` the bytes
  drawn.
- New warning code `color_out_of_range` (never for hue); `variable_not_allowed` and
  `dimension_mismatch` reach colour fields as warnings.
- Events: none new. Clients refetch the map on the model update event when
  they show it.

## Order

1. (Done.) Core: colour fields, their checks as warnings, the model's
   colours; API, GUI materials editor, book. Views draw preview colours.
2. (Done.) Material map in 1D: sampling, the endpoint and its warnings;
   the geometry view's image and time slider.
3. 2D, with the 2D geometry view; 3D with the 3D view.

Each slice is checked in the GUI on two test projects, kept saved:

- **Graded slab:** ε_r rising linearly across a slab, its colour following
  it in `$z`.
- **Switching slab:** σ (or ε_r) switching on in time, its colour following
  it in `$t`.

Both have a field monitor of E over time across the domain, so the
material's colour can be compared with what the field does.

## Later

- Property variables in colour expressions (`$eps_r`, `$sigma`, …), so a
  colour can follow a property without repeating it.
- Results drawing the map at the field's time behind field series.
