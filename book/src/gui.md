# The GUI

## Layout

```
┌──────────────────────────────────────────────────────────────────────┐
│ Odezva   [Slab ×] [Filter ×] [+]           ● connected  Solvers  ⚙   │
├──────────────┬───────────────────────────────────────────────────────┤
│ Project      │ Slab   ↶ ↷   Edits not checked  [Check project]        │
│ Materials    ├───────────────────────────────────────────────────────┤
│ Domain       │  geometry view: the z axis with objects, padding,      │
│ Geometry     │  boundaries, elements, ports, plane waves and probes   │
│ Signals      ├───────────────────────────────────────────────────────┤
│ Setups       │  editor of the selected section: a list of entities    │
│ Sweeps       │  and a form for the selected one                       │
│ Optimizations│                                                        │
│ Jobs         │                                                        │
│ Results      │                                                        │
├──────────────┴───────────────────────────────────────────────────────┤
│ Issues (3) · Jobs · Parameters                                        │
└──────────────────────────────────────────────────────────────────────┘
```

- **Projects** open as tabs, on their geometry. The start page lists open
  and saved projects and creates new ones. Saved projects sit in
  [folders](files.md#folders), with a 1D, 2D or 3D badge each; drag a
  project or a folder to move it, the pencil renames it, and the filter
  finds projects by name. A tab's × closes its project
  like **Close**, asking first if it has unsaved edits, and moves on to
  the next open project. More tabs than fit scroll with the wheel, with no
  scrollbar: a fade at either end shows that more lie beyond, and the
  current project's tab stays in view.
- **The section menu** collapses to icons, and expands again, with the
  button at its foot. The choice is remembered, separately for Results,
  whose own list beside the menu keeps it collapsed until expanded there. A
  menu taller than the window scrolls.
- **Parameters** are a tab of the bottom panel, next to Issues and Jobs, so
  they can be edited from any section, with the field that uses them in
  view.
- **Expression fields** show the expression you typed and, beside it, its
  value in project units, or why it has none.
- **Check project** updates the model: it evaluates the whole project,
  shows the edits in the view and the mesh, and refreshes the Issues
  panel. Runs do not need it, since a run always takes the project as
  it is. An
  issue links to the entity and field it is about. A project opens with its
  model built, so this is needed only after edits.
- **Every warning is in the Issues tab**, in one list, and nowhere else:
  - the model's errors and warnings;
  - the solver's warnings from each setup's newest finished job, and from
    the job open in Results or Jobs. A sweep's or study's warnings come from
    its newest 100 points. Each message is listed once, with where it came
    from counted (“2 jobs (…)”, “37 of 100 newest points of job …”), and
    links to the newest job that gave it;
  - a setup its solver cannot run as given: a missing solver, excitations
    together, a setting or diagnostic the solver does not take;
  - an optimization that cannot run as set;
  - a dispersion table fitted past its limit.

  A form keeps only what explains an input or the action just taken.

  Each is one line: the message, cut to fit, and where it is, short
  ("job 3a525b2c", "3 jobs"). Clicking the line shows the whole message
  and where it came from; the arrow at its end goes to it.
- **Selection is shared** between the geometry view and the editors.

## Editing in the 1D view

- **Drag an object** to move it. By default drags are free: the object slides
  over others. Where objects overlap, the one later in the geometry list
  wins.
- **Drag an edge** to move one end of one object.
- **← and →** nudge the selected object one grid step (Shift: ten),
  sliding over others as free drags do. A burst of presses is one edit,
  saved a moment after the last; Escape drops it before then.
- **Hold Ctrl** to align: positions snap to other objects' ends (within a
  few pixels) or to a grid, touching objects stay together, and drags stop
  at other objects. Ctrl can be pressed during a drag.
- **Drag a probe** to move it.
- **Double-click** an object to split it there, **Delete** removes the
  selected object.
- Only plain numbers move. An end written as `30 + d` cannot be dragged; edit
  the expression instead.
- **Mesh:** the mesh button, in the Geometry section only and off on
  every load, draws the mesh a setup's mesher makes of the
  updated model: a line at every node, the PMLs shaded outside the
  domain, and a strip under the objects coloring each cell by its cells
  per wavelength (green 20 or more, amber 10 to 20, red fewer). It needs
  a job service, and an updated model after an edit. Beside the button,
  the mesh's status icon turns while meshing and warns of an error;
  hovering tells how meshing went, and clicking opens the setup (a picker
  when there are several) with the cells, cell sizes and fewest cells per
  wavelength. An unchanged model and setup take the mesh made before, so
  hiding and showing it again, or an edit undone, does not mesh again.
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
- A **disabled** object (the power button on its row in the geometry
  list) is not drawn; the list marks it "disabled".
- A node that **ignores clicks** (the pointer button beside the power
  button on its row) lets clicks in the 2D and 3D
  views pass through it, and all in it, to what lies behind: for a box of
  background or a radome around the parts to pick. Both buttons show on a
  row under the pointer, and stay shown while set. The browser remembers
  ignored clicks per project; the project does not change.

## The 3D workspace

3D projects show the whole structure in perspective where 2D shows its
canvas: the solids in their material colors, the domain with its padding
(dashed), electric, magnetic and periodic faces as tinted planes (the
legend names them), and the axes at the domain's corner, red x, green y
and blue z, each lettered at its tip.

- **Drag** turns the view, **right-drag** pans and the **wheel** zooms.
  Until you move it, the view follows the canvas's size; *Fit* frames the
  domain again.
- **Click** a solid to select it in the geometry section; the selected
  one is tinted and outlined, and a selected group or boolean tints all
  that is in it. Of things meeting where you click, such as a sheet on a
  substrate's face, the smaller one is picked. Clicking the same thing
  again selects what holds it, then what holds that, and after the
  outermost the thing itself again. A click on empty space
  clears the selection. Where
  things overlap, press and hold still for a moment: a list of every node
  under the pointer, nearest first, each followed by the groups, mirrors,
  arrays, booleans and other nodes that hold it, opens to pick from
  (Escape closes it).
- **Hide** (the eye on a row of the geometry tree, shown on hover)
  leaves a node, and all it holds, out of the 2D and 3D views, so what
  lies behind or inside it shows; it stays in the model, and the eye
  stays lit while it is hidden. Which nodes are hidden is kept per
  project in this browser, not in the project.
- *Focus* (the crosshair), or **F**, turns the view about the selection:
  it moves the point the view turns about to the selection's middle,
  keeping the distance and the direction. An operand, drawn only as part
  of its boolean, is focused by its own box.
- *Axes* (the three arrows) shows or hides the axes at the domain's
  corner; they are shown at first.
- *Orthographic* (the box) switches between perspective and orthographic
  projection, keeping what the view shows at the point it turns about;
  in orthographic projection the wheel zooms without moving the view.
- The **view cube** in the bottom right corner turns with the view, in
  the view's projection, with the axes (red x, green y, blue z, lettered
  at their tips) from its corner at −x, −y, −z. A
  click on a face's middle looks at that face (top, bottom, front −y,
  back, left −x, right), on one of its edges along that edge's diagonal,
  and on a corner from that corner, an isometric view: each keeps the
  distance and the point the view turns about. Dragging the cube turns
  the view, as in Fusion 360.
- *See through* (the eye) draws every solid translucent, to show what lies
  inside others.
- **Mesh:** the grid-lines button (in the Geometry section only, and off
  on every load, as meshing a large model takes time) draws the mesh a setup's mesher makes
  of the updated model on one plane, normal to x, y or z (yz, xz or xy,
  moved line by line with the slider): its lines, with the PML tinted
  around the extent, whose box is drawn. Along the extent's edges, bands
  mark the slabs of cells whose worst cell has fewer than 20 cells per
  wavelength (amber) or fewer than 10 (red). Its status icon is as in
  1D. The lines are drawn over everything, and the half of the scene on
  the camera's side of the plane is cut away; a solid the cut opens shows
  its inside. The layer of cells beside the plane on the kept side is
  filled with each cell's material, as the solver samples it at the
  cell's center (the background left clear), so curved and slanted
  surfaces show the steps the solver sees. Faces lying on the plane, such
  as copper on a board's face, show over those cells.
- A selected plane wave shows as an arrow
  along its travel with a red one along its E, a waveguide port as its
  face; a selected probe shows as a dot, a monitor as its
  region's box, a voltage as its path, a dot at its start and an arrow at
  its end, and a current as its loop with an arrow the way it runs. Paths
  and loops are drawn as given; the solver takes a path's ends to the
  nearest mesh lines and a loop's sides and plane to the nearest cell
  centers.
- Shapes and transforms are edited in the form: x, y and z, and the axis a
  rotation turns about. *Shape* turns an object into a box, sphere,
  ellipsoid, cylinder, cone or torus filling the same box, its axis
  along z. *Extrude* and *Revolve* on a 3D sheet put it in a new extrude
  or revolve node as its profile: a solid it sweeps along its axis, or
  about a line in its plane.

## Points and regions

Forms give a point or a region in the project's axes: z in 1D, x and z in
2D, x, y and z in 3D. This holds for probes, monitor regions, elements,
discrete ports, sources, field sources and current densities. A new probe,
element, port or source starts at the middle of the objects' bounding box;
a monitor region starts as that box, and a current density 1 mm around its
middle along each axis. A region is a table, an axis to a row, its ends in **From** and
**To**. In a field monitor's, an axis whose ends are equal reads "point"
under its letter: one plane of nodes there. An axis where the region is
less than the whole domain (the objects' box and the padding) gives the
domain's span in its tooltip. List summaries give points as `z = 3` in 1D and
`(x, z)` or `(x, y, z)` otherwise.

Both views draw every element and every discrete port, voltage source
and current source as its schematic glyph, what it does rather than a
package it might come in, in any section:

- **Glyphs**: a resistor is a zigzag, an inductor humps, a capacitor two
  plates; a series RLC strings its parts along the path, a parallel one
  sets them between two rails. A diode is a triangle and bar, a Touchstone
  block or circuit a box. A voltage source is a red circle with + and −, a
  current source a blue circle with an arrow, a discrete port an orange
  box with + and −.
- **Directions**, for an angle of 0° (180° swaps them):
  - a diode's triangle points the way forward current flows, to the bar
    at its cathode, at `end`;
  - a voltage source's + is at `position`: it holds E along its
    direction, and E runs from + to −. A port, a resistor in series with
    such a source, shows the same + and −;
  - a current source's arrow is the current through it, which leaves at
    `position`: it drives E along its direction as a voltage source does;
  - a circuit's box has a dot at its pin, node 1, at `position`, its
    ground at `end`.

  RLC parts and Touchstone one-ports work the same either way round. In
  1D, where a device's direction lies across the strip, its glyph stands
  along its sheet with 0° up.
- **Terminals**: a dot at `position` and one at `end`, where the path
  starts and ends. The path between them is a thin line up to the glyph,
  never through it; the glyph sits on its middle edge, where the solver
  puts the device, along the run that holds it.
- **In 3D** the glyph turns about its path to face the camera, and the
  terminals stay in front of the geometry, a fixed size on screen.
- **In 2D** a device across the plane, along y (no `end`), is a ring at
  its point: ⊗ when its angle is 0°, along +y, into the screen, ⊙ at 180°,
  empty when it has no direction, with its glyph as a tag above.
- A glyph is drawn to its path's scale but never shorter than about 36
  pixels, so a resistor across a narrow gap still shows from afar.
  Clicking a glyph or a terminal selects its element or excitation; the
  selected one turns the accent color.

## The 2D workspace

2D projects edit on a canvas instead of the strip: the section's list
on the left, the x–z plane in the middle (x to the right, z up, equal
scales), the selected entry's form on the right. Geometry, materials
and domain all show it. Drag the border
of the list or the form to resize it (double-click it for the default
width); the widths are remembered, and 3D projects share them. The canvas draws
the domain with its padding, the objects' bounding box (dashed), the
objects in their material colors in the list's order (the last in front),
each face's boundary, ports on their faces and plane waves as arrows. It draws the selected
output as the 3D view does: a
probe's point, a monitor's region, a voltage's path or a current's loop.

- **The list's order is the drawing order**: the last entry is in front
  and wins where objects overlap. Drag rows to reorder them: the dragged
  entry dims (a group with what it holds), a line shows where it lands
  (just below an open group's row is first inside it), and dropping on the
  middle of a group, outlined, puts it last inside. The empty space below
  the rows puts it last at the top. Alt+↑/↓ in the list moves the
  selected entry one place. Dragging is also how a node moves into or out
  of a group: the forms have no order or group controls.
- **Ctrl-click** a row to pick it too, or drop it; **Shift-click** picks
  every row from the last one clicked. Several picked nodes make a new
  boolean or a repeat, and a bar above the tree hides or shows, disables
  or enables, or deletes them all; a row's eye or power button does the
  same to all of them when the row is picked. Disabling and deleting are
  one step to undo. **Escape**, or a click on the empty space below the
  rows, clears the picked nodes and the selection. The selected row is
  tinted with the accent and barred on its leading edge; the others
  picked with it are tinted lighter.
- **Elements, excitations and outputs** are edited in the geometry tree
  too: those in a node (`placing.parent`) are listed under it, after its
  nodes, the others at the bottom of the tree, each with its kind's icon
  (a bolt, a tower, a scan line). A click on one shows its form on the
  right and marks it in the views; a click on its symbol in a view does
  the same. Its row's eye hides it in the views (and in results' views),
  its pointer lets clicks pass through it, and its power button disables
  it (struck through, left out of the model and the views). Picking with
  Ctrl and Shift reaches loads too, so the bar above the tree hides,
  disables or deletes nodes and loads together. **Delete** deletes the
  selected one. The buttons beside the filters add an element, an
  excitation of a kind, or an output of a kind; with a node selected, one
  with points goes in that node, starting at its origin (in its frame),
  a region as a 1 mm box around it. **Drag** one onto a node
  to put it in that node, or onto the empty space below the rows to take
  it out of any; its points stay as written, now in the new node's frame
  (as the form's *In node* does).
- **Filters** above the tree (geometry, elements, excitations, outputs)
  choose what it lists. With the geometry left out, the nodes that hold a
  listed element, excitation or output stay, opened, so each keeps its
  place.
- A solid's or shape's form, and a group's or boolean's, has a
  **Bounding box** section below Transform, folded until opened (its
  header then gives the size): a table of each axis's min, max and size
  where the model puts it, around every enabled solid or shape a group
  holds (copies left out). An operand's row names no material, as its
  boolean's fills it; selected, its edges are drawn over everything in
  the 3D view, since only its boolean is drawn as a surface.
- **Delete** (or Backspace) deletes the selected node in every view, the
  3D one included, outside a field. Deleting anything Undo can bring
  back asks nothing; deleting jobs, runs and saved files still asks.
- **Solids and shapes**: the GUI calls an object node a *solid* in 3D
  and a *shape* in 1D and 2D; the API's kind stays `object`.
- **Geometry is a tree**: groups (the shapes icon) hold objects and
  groups, and can be collapsed. The add buttons above the list (a box,
  or a square in 1D and 2D, then the shapes icon, each with a plus) add a
  solid or shape and a group to the selected group; dragging a row moves
  it to another group.
- **Gizmos**: the selected object or group shows its frame. Drag inside it
  to move, a square handle to scale about the pivot (Shift keeps the
  proportions), the round knob to rotate about the pivot (Shift: 15°
  steps). Ctrl snaps moves, handles and turns (see below); Escape
  cancels. The cross marks the pivot; a first rotation or scale puts an
  unset pivot in the middle. Pressing an object inside the selected group
  moves the whole group.
- **Arrow keys** nudge the selected object or group one step of the
  finest grid lines shown (Shift: one spacing). A burst of presses is one
  edit, saved a moment after the last; Escape drops it before then. In
  the list, ↑ and ↓ select instead.
- Gizmos edit the transform (see
  [Geometry](project/geometry.md#transforms)); its form shows the same
  values in its Transform section, folded until opened (the GUI
  remembers), with "set" beside it when the transform is not none.
  *Pivot to middle* moves the pivot without moving anything. A transform
  with expressions is edited in the form only.
- **Mesh:** the grid-lines button (Geometry section only) draws the mesh
  a setup's mesher makes of the updated model, as in 1D: its lines along x and z, thinned where
  they would crowd, the PML shaded around the extent, and cells with fewer
  than 20 cells per wavelength in amber, fewer than 10 in red. Its
  status icon is as in 1D.
- **The grid** has round values about 90 px apart, the same on both axes,
  and fainter minor lines between them. The grid button sets, per project:
  whether it shows; its spacing in the project's unit (empty: one that
  follows the zoom; a set spacing thins to every 2nd, 5th, 10th… line when
  the lines would be closer than 6 px); how many parts minor lines divide
  the spacing into (1: none; they show only while 6 px apart). The
  settings are kept in the browser, not in the project.
- **Snapping** is on Ctrl, to what the two snap buttons below the grid
  button turn on, per project:
  - *Objects* (the magnet): while moving, a corner, edge middle, center
    or quarter point of what moves goes onto such a point of another
    object within 8 px; failing that, a point goes onto another object's
    edge, or another object's point onto an edge of what moves. Points
    win over edges. A square marks a point snap, a cross an edge snap.
    Point snaps are exact; edge snaps are exact across the edge and
    rounded along it. Curves snap to their drawn outline, close to but
    not exactly on the curve. A moved group snaps by everything in it.
    A corner handle goes onto another object's point or edge the same
    way, exactly; a side handle lines its side up with a point beside it.
    A turn makes a straight edge or an ellipse's axis of what turns
    parallel or perpendicular to one of another object, within 8 px at
    the pointer.
  - *Grid*: moves and handles go to the finest grid lines shown, and
    turns align edges and axes with the grid's. With both on, a near
    object wins over the grid. Shift's 15° steps win over both.
- The mouse wheel zooms about the pointer; dragging empty space (or with
  the middle button) pans; a click on empty space clears the selection.
  The fit button frames the domain, and the view follows the window until
  you pan or zoom. The corner shows the pointer's x and z.
- Shapes are edited in the object's form: the shape type (another type
  keeps the place and size), its fields, and a polygon's points, which
  *Edit as text* takes pasted as lines or JSON. A point's ⋯ menu makes it
  a [stretch](project/geometry.md): *Stretch in $u* turns it into a
  straight run in `$u` to the next point, to reshape with formulas, with
  `$u`'s range and its segments beside; its row's number is marked ∿.
  The views draw a stretch's points as the editor samples them. A
  straight wire's points have the same ⋯ menu.

1D projects keep the strip above the editors; objects there take their
transforms too, and an object moved by a transform is edited in its form.

## Undo and redo

The arrows in the project bar, or Ctrl+Z and Ctrl+Shift+Z (Ctrl+Y), undo
and redo your edits, a whole drag or split as one step. The history belongs
to the GUI, one per open project, and is lost when you reload the page or
close the project. Edits made by scripts are not in it.

## Saving

Projects are kept open in the editor service until you close them. Save
writes the project file. **Save as** saves the project, as it is now, as a new
one under a name and folder you give (its own folder to start with), and
goes on in the copy, on the same page: the original closes, its file as
last saved, and its jobs stay with it. Leaving or reloading the page with an unsaved
project asks first (the edits would stay in the editor, but the undo history
would not).

## Running

**Run** in the project bar or in a setup submits the setup to a job
service. With several services, it goes to the least busy one that hosts the
setup's solver. The arrow beside **Run** lists each service with its load,
to pick one by hand; each job shows the service it runs on. **Split
across services** in the same menu runs the setup as a
[split job](jobs.md#split-jobs): its excitations divided between the
workers of every connected service that runs its solver, joined into one
job on the least busy. **Split by frequency** runs it in slices of the band
instead, one per worker. The menu shows as well for one service with
several workers. A split job lists its parts beneath it, each with its
excitations, and an optimization run its points (*Point n*, or
*Verification of point n*, with their parameter values), mesh passes
theirs (*Pass n*); the chevron
before a job shows or hides its parts, hidden at first. A job's details
panel takes the width the forms do, dragged at its edge; its results list
each output once, with how many points a sweep's or study's holds. Point values show four significant digits, as plots do, the exact value
on hover. The Jobs panel shows queued and running jobs with their progress;
jobs whose project has changed since are marked *outdated*. **Combine**
on a finished job opens a table of the terminals it solved, each with an
amplitude and a delay, and queues their
[combination](jobs.md#combining-runs); a combination is listed as
"combined from" its source job. The Results
section plots probes, monitors and S-parameters, each listed with what it
measures (*E*, *Surface current Jₛ*, *Voltage*) and its kind, with its parameters
as the job ran them, and offers every dataset for download as `.npy` or
JSON. The diagnostics a setup asked for follow under **Solver data**: their
values in a table, their arrays plotted against their axes (two-dimensional
ones with a slider).

A surface current or charge monitor (2D and 3D projects; its region box reads
**Every conductor** when unchecked) shows in the 3D view: the
conductors' triangles colored by their value, with the structure drawn
as for planes ([design](design/surface-currents.md#in-the-gui)).

- The current shows as a component, its magnitude or the whole vector,
  with the parts, peak, RMS, dB and the phase player of field maps; a
  time monitor plays its frames. The charge, a complex scalar at a
  frequency, has Re, Im, |·|, RMS and the player.
- Each triangle is one value. **Interpolate** blends them at the corners
  within a face (cells whose normals are within about 37°), not across
  a box's edge.
- The triangles stand a little out of the metal, so both faces of a
  thin sheet show.
- **Arrows** (under **View**) stand on the surface along the current at
  the instant shown, one per cube of about the chosen density and per
  face direction.
- The readout gives the value under the pointer, the triangle's position
  and its normal out of the metal.
- **Data and downloads** has the arrays and **VTK** (`.vtp`).
- In a 2D project the surface is the outlines, drawn as thin prisms a
  tenth of the structure's size deep along y, so they show both looking
  along y and from the side. The objects are drawn as extrusions as
  deep.

Fields are plotted along z in 1D, with the objects behind them as bands.
In 2D, monitors show as a **map** over x–z, z up and at equal scales,
with a color bar and the value under the mouse below it:

- Buttons name the components by their field (Eₓ, Eᵧ, H_z; S for the
  power flow, J for the current density). With two or more components,
  one more shows the magnitude of the whole vector, |E⃗|. Phasors, complex,
  are written with a hat (Êₓ, |Ê⃗|), real values such as the field at an
  instant without; these names use a math font shipped with the GUI.
- A frequency monitor's phasors show, by **Time**, at an **Instant** of
  the period, or by their **Peak** or **RMS** over the whole period.
  Signed values take a blue–red scale about zero, the others a blue one
  from zero.
- **Peak** and **RMS** show the largest value and the root-mean-square
  over one period, without picking a phase, and have no player unless
  arrows or field lines show. For the
  magnitude, with
  E⃗ = a⃗ + jb⃗, |E⃗(t)|² swings about (a⃗·a⃗ + b⃗·b⃗)/2 by
  √(((a⃗·a⃗ − b⃗·b⃗)/2)² + (a⃗·b⃗)²). |Ê⃗| itself is √2 times the RMS. A
  component's RMS is its modulus over √2, and its peak the modulus.
- **Scale** shows magnitudes linearly or in **dB** under the top of the
  range, down to a **Floor** (−40 dB by default, remembered), which shows
  weak fields beside strong ones. It is one setting for all that shows:
  planes, isosurfaces, fog and arrows. Arrows show a magnitude, so with
  them on dB can be chosen beside a signed plane, which stays linear.
  **Max** fixes the top of the color range (0 dB on a dB scale) for the
  result shown, and **Min** the bottom of a linear magnitude's; stronger
  values take the top color, weaker the bottom one, and empty goes back
  to the values' own range: up to their 99th percentile, so the
  strongest hundredth, such as the spike at a feed gap, saturates rather
  than leave the rest in one color.
- The color bar's ends are handles, as in CST: dragging one moves that
  end of the range, its value shown as it goes (a signed range moves both
  ends as one; on a dB scale the top is 0 dB's reference and the bottom
  the floor). A fixed end is filled; a double-click on it, or the × beside
  it, gives it back to the values. The arrows' own bar has them too.
- A 3D result's cuts and planes share one scale, its whole volume's
  range (and 0 dB at the volume's 99th percentile), so a cut where the
  field is weak looks weak and cuts compare.
- **E⃗** (after |E⃗|) colors each point by all three components of the
  real field at the instant shown: **Re**, **Im**, a phase played, or a
  series' frame. Its **Colors** are its own:
  - **Direction × strength** (the default) and **Direction only**: the
    hue gives the direction in x–y, lighter toward +z and darker toward
    −z; the first also fades weak fields to the background.
  - **RGB = x, y, z** (signed, gray at zero) and **RGB = |x|, |y|, |z|**
    (black at zero).

  A disk of the x–y plane, with swatches for ±z, stands for the color
  scale. The top of the range takes full color, and **Max** sets it. The
  readout gives the components and the length.
- **Instant** shows the real field at one instant, with a player
  through one period under the map. Its **Re** and **Im** buttons jump
  to the two instants that are the phasor's real and imaginary parts:
  φ = 0° and φ = −90° (270°). They stay lit while the player stands
  there, but not while it plays, so the name does not flicker as it
  passes; and frame counts are multiples of four so 270° is a frame.
  The vector E⃗ shows only at an instant. Each frame
  (36 by default, 10° apart; the count is chosen in the player and
  remembered) shows the field at that instant, Re{c·e^{jφ}} of
  each phasor c, so the real part is φ = 0° and the imaginary part
  φ = −90°. The color scale holds the peak over the period, and the
  player shows the frame's time within it, such as t = 0.05 / 0.2 ns. With the magnitude chosen, it
  plays the length of the vector at each instant. A 1D monitor has the
  same **Phase** button beside its component: the curve at each instant
  between ±|c|, on a fixed axis.
- **Space** plays and pauses a player, unless the focus is in a field;
  with several on screen, the one last used. A field map opens on |E|
  (the magnitude) until another component is picked.
- In the 3D view, the pointer reads the plane under it. The readout
  gives the value there, blended between nodes like the pixel when
  **Interpolate** is on, its point, and a swatch of the pixel's color. A
  mark on the color scale shows where the value sits. Clear pixels
  (conductors) let the pointer through to the plane behind. While the
  field plays, the readout follows it.
- **Arrows** (3D view, field monitors) show the field's direction at the
  instant shown: the player's, or the series' frame. They and field
  lines always draw the whole vector, whatever **Shows** and **Time**
  pick, so they have a card of their own, **Vectors**, and keep the
  player while **Peak** or **RMS** colors the planes.
  - **In the volume** (the default, as in CST) stands them on a lattice
    through the whole volume, colored by strength. With no plane shown,
    the color scale is theirs, |E⃗| at that phase.
  - **On the planes** draws them dark on the planes shown.
  - About as many as the density says stand along the longer side, each
    at its nearest node. The density is a field to drag sideways, as in
    Blender: a click types it, the wheel and the arrow keys step it.
    None stand in conductors. On a linear scale none stand where the field
    is under 8 % (3 % on planes) of the top; on a dB scale none under the
    floor, so raising the floor clears the weak field from the volume.
  - The top is the 99th percentile of the field's strength over the
    period or the series, so a spike at a feed gap does not shrink the
    rest; the few arrows above it are drawn full.
  - **Length by strength** follows the scale. On a linear one an arrow is
    as long as its spacing at the top; on a dB one its length goes by its
    level over the range above the floor (full at the top, half halfway
    down), so weak and strong fields show at once, as CST's smart scaling
    does, and so do the colors, the bar then in dB. A short one keeps 40 %
    of the full width, so it still shows. **Fixed length** draws them all
    full.
- The 3D view's camera is the geometry editor's: a drag turns it, a
  right-drag pans, and the wheel zooms toward the point under the
  pointer. The view cube looks along a face, edge or corner, and turns
  the view when dragged; the box button switches to orthographic
  projection and back; **Fit** returns to the first view.
- **Fog** (3D view, volume monitors) draws the value shown as a glowing
  fog through the whole volume, in the color scale's colors, so a signed
  value shows both signs in their own colors. It is clear under
  **from**, a share of the color range (of the distance from zero for a
  signed value). A linear scale and a dB scale keep a start each, 10 %
  and 50 % by default, since on a dB scale weak fields take much of the
  range: 50 % of the default 40 dB is −20 dB. It then thickens toward the top as the
  share above it to the power 1.5. It glows more than it hides: it takes
  less than half of the light it adds from what lies behind, so a strong
  core shows through the weaker fog around it. Density and from are
  fields to drag. Rays through the volume's box step
  through a 3D texture of the values, placed on the grid's uneven nodes
  through a lookup per axis, and end in conductors, so metal hides the
  fog behind it; the fog in front of metal still shows. It follows the
  phase played and the series' frames.
- While a result's arrays load, an empty view holds the place of its
  map, laid out as it will be.
- **Field along a line** (the ruler at a flat map's top right, scalar
  maps): with it on, a drag across the map draws a line, from the filled
  end to the open one, and a plot over the map's top shows the values
  along it, by distance, blended between the nodes. It has a gap where
  the line crosses a conductor, and follows the phase or time as they
  play. Another drag draws a new line; × removes it. In a 3D view,
  **Cut** shows a plane flat, where the ruler is.
- **Isolines** (Display card, scalar field maps) draw lines of equal
  value on a flat map and on each plane of the 3D view: 3 to 19 levels
  spread evenly inside the color scale, its ends left out, so on a
  diverging scale an odd count puts one at zero. They are found by
  marching squares on the nodes, each crossing placed linearly along a
  cell's edge; an ambiguous cell joins as its mean says. Cells touching
  a conductor draw none. They are dark in either theme, since they lie
  on the colors.
- **Field lines** (3D view, volume field monitors) trace the field at
  the instant shown, as arrows take it, up to the number chosen (5 to
  400, a field to drag). Each line steps along the field's direction by
  RK4, the field trilinear in each cell, a cell's crossing per step
  along the line, and stops at the volume's edge, at a conductor, where
  the field falls under 2 % of its largest, after three lengths of the
  box, where it closes on itself, as around a wire, or where it keeps to
  one spot, circling or turning back and forth, as at a conductor's
  edge. Points where it neither turns nor changes in strength visibly
  are left out. Seeds go where the field is strongest, one in each of
  about as many blocks as lines and none where a line already passes, so
  the lines spread. They are colored by strength on the sequential
  colors, the strongest full.
- An **Isosurface** (3D view, volume monitors) shows where the value
  shown reaches a level through the whole volume, at the slider's share
  of the color range: a signed value has one surface at each sign, a
  magnitude one. Each takes its level's color, see-through, and the
  levels mark the color bar. It follows the phase played and the series'
  frames, and stays open where it meets a conductor. It is built by
  marching tetrahedra: each cell splits into six along its diagonal, so
  the surface is exact for a field linear across the cell and needs no
  case tables.
- Field lines and isosurfaces are made in the background, so the view
  keeps turning and the field keeps playing while they are. Until the
  next phase's are made, the last stay on the view. A snapshot's field
  lines and isosurfaces are made for the period's next phases ahead, as
  soon as they are on, and kept per phase, so the period plays with them
  in step. Isosurfaces have a worker of their own, which holds the
  snapshot's field and works each phase's values out itself; on a
  150 × 84 × 63 grid a phase takes about 40 ms, so a period of 36 frames
  is ready in under two seconds. Field lines take about 80 ms a phase
  there, so up to three workers make phases side by side, each holding
  the field: the first lines show in about 0.1 s, the period in about
  1.2 s.
- A time monitor plays its frames with the same player as in 1D, on one
  color scale for the whole run, so frames compare. Its top is the
  99th percentile over every frame, as a snapshot's is over its values,
  so the few points at a conductor's edge, often a hundred times the
  rest, do not leave the field looking empty. **Smooth** (on by
  default) plays between frames too, blending the two around each moment
  linearly, so a coarse step still moves smoothly; off, it steps frame
  by frame.
- Energy and loss densities show as maps too.
- **Interpolate** (on by default, remembered) blends linearly between
  the grid points, which are the mesh's nodes; off, each point's value
  fills the cell around it, which shows the mesh but looks blocky on a
  coarse one. The recorded values are the same either way. Where the
  result gives each point's material, each pixel takes the material the
  project's geometry has there and blends only points of that material,
  since the field jumps between materials (with none around, it takes the
  nearest such point within two cells). Perfect conductors are left clear,
  as no field is inside them, in their own shape even on a coarse mesh.
- **Structure** draws the project's objects over the field in their
  material colors, outlined; **Fill** sets how opaque their fill is, down
  to outlines alone. Both are remembered in the browser. The objects are
  the project's as it is now, not as the job ran it.

In 3D a monitor's volume shows on a **cutting plane**, as CST's 2D/3D
plots do: buttons pick the plane (yz, xz or xy, normal to x, y or z),
and a position field moves it through the monitor's nodes. As Blender's
number fields, the field shows the position, filled as far as it lies
along the volume: a drag sideways moves it (Shift for finer), a click
types a position, which goes to the nearest node, and the arrow keys
step one node. The plane is drawn as the 2D map above, with every view,
player and phase animation; a plane monitor opens across its thin axis,
and a line of points plots along its axis. **Structure** draws the
objects' section by the plane. Probe and region texts give x, y and z.

**Cut** and **3D**, a switch at the view's top middle since it changes
the whole view, choose between the flat cut and a 3D view, which has a plane normal
to each axis, each switched on or off and moved through the nodes by its
own position field, crossing inside the volume's box with the objects drawn
see-through (**Structure** and **Fill** apply). A drag turns it, a
right-drag pans and the wheel zooms. Every view of the cut works on the
planes: components, parts, the phase animation and a time monitor's
player, on one color scale for all the planes shown. The choice is
remembered. The planes stand in aligned rows, each with its switch and
position field, under a **Planes** switch for all of them (a dash
when only some are on). They start off, so the view opens on the
objects, a monitor one node thick too: it has only its own plane, shown
alone when switched on, named "the monitor's plane", with its position
fixed. A monitor's **Region** shows as the same table of its ends, an
axis it records a single node along marked "point". A result's
parameters show the values its job's snapshot fixed, as numbers, not the
expressions they were written as. A
map's view runs to the pane's edges, and everything stands over it, as
in Blender's viewport: the value under the pointer at the top left, the
color bar with its unit at the left edge, the lettered axes at the
origin, the controls on the right and the player at the bottom. The
mouse controls show as the view's tooltip. Computed values, on color bars, in
readouts, in the player and across the results (charts, far fields,
resonances, diagnostics), show four significant digits with a true
minus sign, and an exponent only past 10⁵ or below 10⁻³; values typed
in, such as a monitor's frequency, show whole. The button at the top right, or N
as in Blender (not while typing in a field), hides or shows the
controls, remembered. They fold into cards, which scroll
together when taller than the view, with a thin bar that shows only
while the pointer is over them, as in
Blender's side panels: the first, titled with what the result is (such
as **Field at 5 GHz**), lists its quantity, frequency and region;
**Scalars** picks what value shows (**Shows**) and when (**Time**), and
holds everything that draws it: the cutting plane, or in 3D the planes,
the isosurface and fog; **Vectors** holds arrows and field lines, which draw
the whole vector instead; then **Display** and **Data and downloads**.
The first and the last are closed at first; each
card stays open or folded as last left. The player lies over the view's
bottom edge, as on a video: the slider across, the buttons and the
instant below it, hidden while playing unless the pointer is over the
view. On the results page the sections shrink to icons, since the
results have their own list beside them. Other results keep their
arrays and VTK files folded under **Data and downloads** below them.

A **far field** shows its quantity (realized gain, gain, directivity,
radar cross section or |E|) in dB or linear, with a range in dB, and a
summary: the peak and its direction, the powers, the radiation and total
efficiencies, and the 3 dB beamwidth of the cut shown. In 3D a pattern
surface, its radius and color the value, turns with a drag, beside a
polar cut at a φ (over θ, the opposite side to the left) or at a θ (over
φ); in 2D one polar plot runs around the x–z plane. Pointing at a polar
plot reads it.

Complex results (spectra, S-parameters, conversions) offer the same views,
chosen per kind of chart and remembered (Z- and Y-parameters show their
real and imaginary parts until another view is chosen):

| View | Shows |
|---|---|
| Magnitude (dB), Magnitude (linear) | 20·log₁₀\|x\|, or \|x\| |
| Phase, Phase (unwrapped) | ∠x in degrees, wrapped to ±180° or continuous |
| Real part, Imaginary part, Complex | Re x, Im x; Complex draws both |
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
**Goals**, offered on an output's S-, Z- or Y-parameters when the
project's optimizations have goals on them, draws each goal's target
dashed over its band, or as a marker at a single frequency, on the view
its part reads in (dB, magnitude, phase, real or imaginary part); its
label names the optimization, the entry, the target, the band and, when
the goal refers S elsewhere, to what. It stays as set for every chart.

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
