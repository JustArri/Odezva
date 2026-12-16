# The GUI

## Layout

```
┌──────────────────────────────────────────────────────────────────────┐
│ Odezva   [Slab ×] [Filter ×] [+]           ● connected  Solvers  ⚙   │
├──────────────┬───────────────────────────────────────────────────────┤
│ Project      │ Slab   ↶ ↷   Edits not in the model  [Update model]    │
│ Materials    ├───────────────────────────────────────────────────────┤
│ Domain       │  geometry view: the z axis with objects, padding,      │
│ Geometry     │  boundaries, elements, ports, plane waves and probes   │
│ Elements     ├───────────────────────────────────────────────────────┤
│ Signals      │                                                        │
│ Excitations  │  editor of the selected section: a list of entities    │
│ Outputs      │  and a form for the selected one                       │
│ Setups       │                                                        │
│ Jobs         │                                                        │
│ Results      │                                                        │
├──────────────┴───────────────────────────────────────────────────────┤
│ Issues (3) · Jobs · Parameters                                        │
└──────────────────────────────────────────────────────────────────────┘
```

- **Projects** open as tabs, on their geometry. The start page lists open
  and saved projects and creates new ones.
- **Parameters** are a tab of the bottom panel, next to Issues and Jobs, so
  they can be edited from any section, with the field that uses them in
  view.
- **Expression fields** show the expression you typed and, beside it, its
  value in project units, or why it has none.
- **Update model** evaluates the project and refreshes the Issues panel. An
  issue links to the entity and field it is about. A project opens with its
  model built, so this is needed only after edits.
- **Selection is shared** between the geometry view and the editors.

## Editing in the 1D view

- **Drag an object** to move it. By default drags are free: the object slides
  over others. Where objects overlap, the higher priority wins, then the
  later object.
- **Drag an edge** to move one end of one object.
- **Hold Ctrl** to align: positions snap to other objects' ends (within a
  few pixels) or to a grid, touching objects stay together, and drags stop
  at other objects. Ctrl can be pressed during a drag.
- **Drag a probe** to move it.
- **Double-click** an object to split it there, **Delete** removes the
  selected object.
- Only plain numbers move. An end written as `30 + d` cannot be dragged; edit
  the expression instead.
- **Colors:** while the model is up to date, the view draws the
  [material map](project/materials.md#the-material-map): each material in
  its color as the model samples it, so a color that varies along z shows
  as a gradient. When a color depends on `$t`, a slider below plays it
  over the preview span, which you can change beside it. After an edit,
  objects take their preview colors until the next update.
  The palette button draws one color per material instead. Field results
  draw the map of the job's own snapshot behind the field, at the field's
  time, unless "Sampled colors" is off.
- Escape cancels a drag. The mouse wheel zooms; Shift+wheel, a middle-button
  drag, or a drag on the axis or empty space pans. The view stays where you
  put it until *Reset view* frames the domain again.
- A **disabled** object (the Enabled box in its form) is not drawn; the
  object list marks it "disabled".

## The 2D view

2D projects show the x–z plane instead, x to the right and z up, at equal
scales. It draws the domain with its padding, the objects' bounding box
(dashed), the objects in their material colors from the lowest priority
to the highest, so what wins is on top, each face's boundary, ports on
their faces and plane waves as arrows along their direction. Clicking an
object selects it; + adds a rectangle right of the others. Shapes are
edited in the object's form: the shape type (another type keeps the
place and size), its fields, a polygon's points and the rotation. Objects
with a priority show it in the list (▲1). Dragging in the 2D view comes
later.

## Undo and redo

The arrows in the project bar, or Ctrl+Z and Ctrl+Shift+Z (Ctrl+Y), undo
and redo your edits, a whole drag or split as one step. The history belongs
to the GUI, one per open project, and is lost when you reload the page or
close the project. Edits made by scripts are not in it.

## Saving

Projects are kept open in the editor service until you close them. Save
writes the project file. Leaving or reloading the page with an unsaved
project asks first (the edits would stay in the editor, but the undo history
would not).

## Running

**Run** in the project bar or in a setup submits the setup to a job
service. With several services, it goes to the least busy one that hosts the
setup's solver. The arrow beside **Run** lists each service with its load,
to pick one by hand; each job shows the service it runs on. The Jobs panel shows queued and running jobs with their progress;
jobs whose project has changed since are marked *outdated*. **Combine**
on a finished job opens a table of the terminals it solved, each with an
amplitude and a delay, and queues their
[combination](jobs.md#combining-runs); a combination is listed as
"combined from" its source job. The Results
section plots probes, monitors and S-parameters, each with its parameters
as the job ran them, and offers every dataset for download as `.npy` or
JSON. The diagnostics a setup asked for follow under **Solver data**: their
values in a table, their arrays plotted against their axes (two-dimensional
ones with a slider).

Complex results (spectra, S-parameters, conversions) offer the same views,
chosen per kind of chart and remembered:

| View | Shows |
|---|---|
| Magnitude (dB), Magnitude (linear) | 20·log₁₀\|x\|, or \|x\| |
| Phase, Phase (unwrapped) | ∠x in degrees, wrapped to ±180° or continuous |
| Real part, Imaginary part, Real and imaginary | Re x, Im x |
| Group delay | −dφ/dω, in the project's time unit |
| Polar | x in the complex plane, with rings of constant \|x\| |
| VSWR | (1 + \|S\|)/(1 − \|S\|), for reflections Sᵢᵢ |
| Impedance | Z₀(1 + S)/(1 − S), real and imaginary, for reflections, Z₀ being the impedance S is referred to |
| Smith chart | S in the unit circle with circles of constant normalized resistance and reactance; hovering reads S and z |

VSWR, impedance and the Smith chart belong to S-parameters and to the
conversion between ports. **Auto scale** fits the axes to the data;
unchecked, it starts from the fitted ranges and takes typed limits for
frequency and value (the polar chart takes its radius). Drag zooms in the
curves over frequency, double-click returns to the scale chosen.

## Solvers

The chip icon in the top bar opens the list of solvers the job services
host, with what each supports and, when there are several services, where
each runs. Each setup says which solver
will run it, and warns when there is none.

## Settings

The gear icon opens settings, all remembered in the browser:

- the theme and the accent color;
- the job services: each one's address, state and load. You can add,
  remove and rename them, and choose whether **Run** picks the least busy
  one or asks every time.
