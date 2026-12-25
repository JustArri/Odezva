# Geometry tree

Status: proposed on 2026-12-19; all eight phases built by 2026-12-19
(see the [roadmap](roadmap.md#7-after-the-3d-fdtd)). Phase 1 built on 2026-12-19: nodes,
booleans, batch edits, paths and the point query, in the editor, the 2D
and 3D FDTD and the GUI ([Geometry](../project/geometry.md)); what it
changed from this proposal is marked *built*. It replaces the geometry of
[the project model](project-model.md#objects), [2D](project-2d.md) and
[3D projects](project-3d.md): objects in groups, the later winning.

The geometry stays a **tree**, chosen on 2026-12-19 over a timeline of
features: a document of named nodes, each standing on its own, which
people edit in the GUI and agents read whole and change one node at a
time. This page makes that tree do what 3D modeling and printed circuit
boards need:

- **booleans**: a hole that takes whatever is under it, not vacuum;
- **more shapes**: profiles with arcs, holes and traces, cones, tori,
  revolved profiles, tapered extrusions;
- **bevels** of chosen edges, without naming edges by index;
- **sheets**: copper thinner than any cell;
- **KiCad boards**, imported with their stackup, nets and pads, and kept
  linked to their file;
- **anchors**: ports, elements and outputs placed on the geometry, moving
  with it;
- **symmetry** stated by the tree: mirror, n-fold and point-group nodes
  whose copies are exact, which solvers may use to run a reduced domain;
- **reactive loads** that repeat with their cell and grade across an
  array;
- **thin wires** for wire antennas thinner than a cell.

What it serves: antennas, waveguides and metasurfaces, often of high
symmetry and loaded with lumped reactances; and printed boards with
on-board antennas. These steer the design without bounding it.

## What others do

- **Tidy3D** builds geometry from nodes: boxes, cylinders, `PolySlab`
  (a polygon extruded along an axis, with a sidewall angle and a
  dilation), `TriangleMesh`, `ClipOperation` (union, intersection,
  difference, symmetric difference of two geometries), `GeometryGroup`
  and `Transformed`. Each is a plain value, so a script reads and writes
  it; the nearest to what we want, and an EM tool.
- **Zoo's KCL** is CAD as code, meant for agents as much as people. An
  edge is reached through a **tag** on the sketch segment that made it,
  and helpers (`getOppositeEdge`, `getNextAdjacentEdge`) name the edges
  an extrusion makes from it.
- **build123d** (and CadQuery) select edges by **filters**: along an
  axis, highest along z, by kind or length, grouped and sorted
  (`edges().group_by(Axis.Z)[-1]`), never by an index the kernel gave.
- **Onshape** keeps a feature list, but its features refer to geometry
  through **queries** evaluated again on each rebuild, rather than to
  stored faces.
- **Fusion 360 and CST** keep a timeline (a history list) whose features
  point at picked faces and edges; editing an early feature can move or
  break what later ones point at, and reading one feature means
  replaying those before it.
- **Symmetry** is a setting in most tools: CST's symmetry planes,
  Tidy3D's `symmetry` per axis, Meep's mirror and rotation symmetries.
  The user asserts it; a structure, source or load that breaks it gives
  wrong fields without a word. Only mirror planes through the domain's
  center, and in Meep 2- and 4-fold rotations, are offered.
- **Thin wires** are an FDTD classic (Holland and Simpson's model): a
  wire thinner than a cell changes the updates of the edges along it
  through its in-cell inductance, ln(Δ/a). openEMS and most commercial
  FDTDs have one; Meep does not.
- **PCB to EM**: gerber2ems (with a KiCad wrapper) and kicad2ems feed
  openEMS from Gerbers or the board; Gerbers lose the stackup and the
  nets. COMSOL imports ODB++ and IPC-2581 with a choice of layers and
  nets. A board file read directly keeps all of it.

## Principles

- **The tree is the data.** Every node is self-contained: its shape, its
  material, its transform, its operation. Evaluating the tree is a pure
  function of it; nothing depends on the order edits were made.
- **Names over indices.** Nodes have names unique among their siblings,
  so a path (`board/top/feed`) names a node as well as its id does.
  Faces and edges are named by what makes them (`x_max`, `corner 2`),
  and selected by filters, never by a number a kernel handed out.
- **One node, one edit.** A change to one node is one request and leaves
  every other node as it was. Several changes go in one batch, one undo
  step.
- **Errors point at nodes.** An issue names the node and the field,
  `board/top/feed: edges[1] matches no edge`, never "the rebuild failed".
- **The solvers keep their input.** The model still hands solvers
  solids with a material, in the order where the later wins; booleans
  and sheets add to that list's kinds, they do not replace it.

## Nodes

```text
Node { id, name, parent?, index?, enabled?, transform? } and one of:

├── group   { }                                    holds nodes; its transform applies to them
├── object  { shape, material, bevels? }           a shape filled with a material
├── boolean { operation, material, bevels? }       union, subtract or intersect
├── sheet   { axis, at, profile, material }        a conductor of no thickness
├── wire    { path, radius, material }             a conductor thinner than a cell
├── array   { counts, steps }                      repeats its children ([arrays](arrays.md))
├── mirror  { plane }                              its children and their mirror image
├── polar   { axis, origin, count }                n copies turned about an axis
├── symmetric { group, axis, origin }              a point group's copies of one part
├── mesh    { source, material, scale? }           a triangle mesh (STL), closed
├── board   { source, ... }                        a KiCad board, its contents generated
```

A boolean's `bevels` round or cut the edges its operands' faces make
(phase 8), so there is no `bevel` node.

- **One kind of id** for all nodes, replacing separate object and group
  ids, so a reference never needs to say what kind it points at. Ids
  stay stable for the node's life; names may change.
- **`object`** is today's object. **`group`** is today's group. *Built:*
  the kind kept the name `object` rather than `solid`, which reads
  wrong for the 2D shapes it also covers.
- Nodes are stored flat with `parent` and `index`, as today, so a script
  addresses any node directly; `GET /geometry/tree` gives the nested
  view, which the GUI's tree list and an agent's first read use.
- **Order**: among siblings the later wins, as today. A group's place
  orders everything in it.
- Stored formats stay at version 1 until the first release. *Built:*
  projects saved before the change, with `groups`, are not read: no
  conversion before the first release.

### Booleans

```json
{ "kind": "boolean", "name": "cavity", "operation": "subtract", "material": 1,
  "children": [
    { "kind": "object", "name": "block", "shape": { "type": "box", ... } },
    { "kind": "object", "name": "bore",  "shape": { "type": "cylinder", ... } } ] }
```

- `union`, `subtract` (the first operand less the others) and
  `intersect`. Operands are nodes of their own (solids, booleans, meshes,
  groups of them), with names and transforms, edited like any node.
- **Operands have no material**: the boolean's material fills the
  result. *Built:* a `material` on an operand is an `unused_material`
  warning rather than refused, so a filled object can be dragged in and
  cleared after.
- *Built:* the result is regularized: the closure of its inside. A body
  keeps the faces it shares with what it cuts, and faces of no thickness
  go, so a bar less a window equals the plates around the window to the
  last bit ([pitfall](pitfalls.md#a-subtracted-window-that-shorted-the-line)).
- A hole cut by `subtract` shows **whatever is under it** in the tree's
  order, which a later vacuum object cannot: a bore through a dielectric
  sitting on a ground plane shows the ground plane, not vacuum.
- Booleans of 2D shapes work the same in 2D projects.

### Sheets

Copper on a board is 18–70 µm thick, against cells of a tenth of a
millimeter or more. Resolving it costs cells for nothing; leaving it out
loses the conductor.

```json
{ "kind": "sheet", "name": "patch", "axis": "z", "at": "1.6", "material": 1,
  "profile": { "type": "polygon", "points": [ ... ] } }
```

- A profile laid flat at `at` along `axis`, of no thickness. Its material
  is a conductor: PEC or a lossy metal (refused otherwise).
- The mesher puts a mesh line through its plane. The FDTD holds the E
  edges lying in it inside the profile at 0, or gives them the lossy
  metal's surface impedance; edges the outline cuts take the share
  inside it, as conformal walls do.
- In 2D a sheet is a segment: a thin strip across the plane.
- A solver lists `sheets` in its capabilities.

*Built* (phase 5, 2026-12-19), with an optional `thickness`. A sheet of
PEC, or of lossy metal at least a skin depth thick at the band's top, is
opaque: it joins the conductors, so its edges are held or take the
metal's surface impedance on both faces, with conformal walls where its
outline cuts cells. Thinner lossy metal is a **resistive sheet** of
conductance σ·t: the E points in its plane take σ·t over the dual cell
across it, in the share of their cell the outline covers, so a sheet of
σt = 1/η₀ passes ⅔ of a normal wave, as the analytic sheet does. Its
profile gives the two axes across `axis` (one in 2D, as a box); a sheet
may not be a boolean's operand. The 2D and 3D FDTD support sheets, the
GPU too, but not of lossy metal, which it does not support.

### Wires

```json
{ "kind": "wire", "name": "dipole", "radius": "0.5", "material": 1,
  "path": [ { "x": "0", "y": "0", "z": "-30" }, { "x": "0", "y": "0", "z": "30" } ] }
```

- A conductor of a `radius` below the cell, along a path. The FDTD
  applies a thin-wire model on the E edges along it: they are held, and
  the H around them takes the wire's in-cell inductance, so a dipole's
  resonance does not shift with the cell size.
- The path runs along mesh edges, along x, then y, then z between its
  points, as elements' paths do; the mesher puts lines through its
  points. With `straight` it runs straight from each point to the next,
  at any angle and off the lines (built 2026-12-23, issue 13).
- An element may sit in a wire: its anchor is a point on the path
  (`{ "anchor": "dipole", "at": 0.5 }`, the middle), and the wire leaves
  that edge to it. That is a loaded or fed wire antenna.
- A wire as thick as a cell is warned about: a solid cylinder is right
  there.
- A solver lists `wires` in its capabilities.

*Built* (phase 5, 2026-12-19), in the 3D FDTD, CPU and GPU: its E edges
are held, and its first ring of cells takes its capacitance and
inductance as materials, ε w on the E edges at its nodes (and past a
free end; w/2 across it at the end) and μ/w on the faces they bound,
each face the least w of its edges, 1/w = 1 + (2/π) ln(0.1985 Δ/r)
(Railton, Paul, Craddock and Hilton's ring; until 2026-12-23 Umashankar's
weighted faces, which grew on staircased wires; until 2026-12-25
w = 2/ln(Δ/r), which read posts too thick). Past w = 1 the faces across
the wire keep μ and the E edges along it one cell out take ε w as well
(Taniguchi, Baba, Nagaoka and Ametani, 2008), so no wave leaves the wire
faster than light and the time step stays the grid's own. A 150 mm dipole resonates at 0.91–0.92 c/2L for radii of
0.1–1.5 mm, higher the thinner, and within 1 % from 40 to 60 cells per
wavelength. Δ/r below e is refused: a cylinder is right there. The anchors
are `start`, `end`, `middle` (half its length) and `points[k]`, so a
discrete port on the middle edge feeds a dipole; the element's edge keeps
its E. A lossy wire along the axes runs as PEC, with a warning; a
straight one takes its loss. Its points and radius
must be constant.

### Symmetry

A metasurface cell with C₄ᵥ symmetry is one eighth of a cell, mirrored
and turned. Modeled that way, the symmetry is in the data: every copy is
exact, an edit to the part edits all of them, and a solver can trust it.

```json
{ "kind": "symmetric", "name": "cell", "group": "C4v", "axis": "z",
  "origin": { "x": "0", "y": "0", "z": "0" },
  "children": [ { "kind": "solid", "name": "arm", ... } ] }
```

A lumped load with `"parent": "cell"` sits in the node too, and copies
with the arm.

- **`mirror`**: its children, and their image across a plane through
  `origin` normal to an axis (or any plane, by normal).
- **`polar`**: `count` copies turned by 360°/n about an axis: Cₙ.
- **`symmetric`**: the copies of a point group about an axis: `C2` …
  `C8`, `C2v` … `C8v` (with mirror planes, the first through the
  structure's first tangent axis), `Cs` (one mirror plane). In 3D also
  `D2h`, `D4h` and `Oh` about a center, for resonator and cubic
  cells.
- Copies of a solid make one union of its material, so parts that touch
  across a mirror plane join without a seam. Copies are named
  `arm[3]` in issues and anchors.
- **Elements, ports and outputs** inside a symmetry node copy with it: a
  loaded C₄ cell has four loads from one. An excitation copies only if
  the node says so (`excitations: "copy"`), since a feed usually breaks
  the symmetry on purpose.
- **Glide and screw** symmetry are a mirror or a turn with a shift:
  `mirror { plane, shift }` and `polar { ..., pitch }` inside an array.
- **As a pattern**: a child that uses the copy's index (`$k`) in an
  expression makes the node a plain pattern, as an array with `$i` is;
  the model then claims no symmetry for it.
- **For the solvers** the model gives, beside the expanded copies, each
  symmetry node that holds: its group, axis and origin, and the domain
  it covers. A solver that reduces by symmetry (the roadmap's
  [symmetries](roadmap.md)) checks the rest itself: that the boundaries,
  the excitation and everything outside the node agree, and runs even
  and odd parts when the excitation does not. A setting no longer
  asserts what the geometry might contradict.

## Shapes

Today's shapes stay. Added:

```text
3D: cone      { start, end, radius, end_radius, inner_radius? }   frustums, tapers, horns
    torus     { center, axis, radius, tube_radius }
    revolve   { axis, origin, profile, start_angle?, end_angle? } a profile turned about an axis
    extrusion { ..., taper? }                                     sidewalls leaning in or out

2D (and profiles):
    polygon   { points, holes? }       points may carry an arc
    path      { points, width, ends? } a trace: a line of a width, round or flat ends
```

- **Arcs** in polygons: a point may carry `through`, a point the arc
  from the previous point passes on its way, as KiCad stores arcs (start,
  middle, end). No radius sign to get wrong.
- **Holes**: polygons the outline leaves out, for zones with cutouts.
- **Path**: what a track is, and what a microstrip line is when written
  by hand: points, a width, round or flat ends. Its segments may be arcs
  too.
- **Taper** on an extrusion leans its sides by an angle, as Tidy3D's
  sidewall angle: etched traces and horn flares.

*Built* (phase 3a): arcs, holes, paths and taper as above. Bevels of
profile corners sit on the point itself (`fillet`, `chamfer` beside
`through`) rather than in a `corners` map, so they move with the point
when points are inserted or removed. Taper is by distance: a point is
inside when it lies as deep in the profile as the sides have moved at
its height, which keeps flat sides flat for any profile, arcs and paths
included; convex corners that move out become round.

*Built* (phase 3b): cones, tori and revolves as above, with
`inner_end_radius` on cones so a horn's wall stays as thick as it
starts (inner radii since replaced by [shells](shell-offset.md)); a revolve's `origin` is optional and its profile is drawn
absolute, in the half-plane of the axis and the first other axis. Box
edge bevels are built on the box shape itself (`bevels` beside `min`
and `max`) rather than on the node, as level 1 below describes: edges
by name, a face name for its edges, or `all`, later bevels replacing
earlier. Containment stays analytic, the most violated of the faces and
each bevel's round or flat cut; three equal fillets round their corner
into a ball, and other corners end where the cuts meet. The facets the
3D solver takes project a grid on each face onto the surface. In 2D the
same bevels round or cut a rectangle's corners.

## Edges and bevels

Bevels come in two levels. The first needs no CAD kernel; the second
does, and waits for one.

### 1. Edges a shape names itself

A shape knows its own faces and edges, so their names do not move when
its fields change:

| Shape | Faces | Edges |
|---|---|---|
| box | `x_min` … `z_max` | the two faces meeting: `x_max·z_max` |
| cylinder, cone | `side`, `start`, `end`, `inner` | `start_rim`, `end_rim`, inner rims |
| extrusion | `start`, `end`, `side k` (profile segment k) | `corner k` (along the axis), `start·side k`, `end·side k` |
| revolve | `side k`, the cut ends | `corner k` |

```json
{ "kind": "solid", "name": "waveguide", "material": 1, "shape": { "type": "box", ... },
  "bevels": [ { "edges": ["x_max·z_max", "x_min·z_max"], "fillet": "0.5" } ] }
```

- A bevel is a `fillet` (a radius) or a `chamfer` (a length). Edges may
  also be picked by filter: `{ "along": "z" }`, `{ "on": "z_max" }`, all
  of a shape's edges with `"all"`.
- **Profile corners** round or cut in 2D, before extruding:
  `{ "x": "4", "z": "0", "fillet": "1" }` on a polygon point. That covers the
  usual EM cases: mitered bends, chamfered patch corners, rounded
  rectangular guides, smooth tapers.
- Containment stays analytic: a beveled straight edge between two flat
  faces takes away the wedge outside a cylinder (fillet) or a plane
  (chamfer) along it, so the conformal walls and the facets work as
  before.
- `GET /geometry/{node}/topology` lists a node's named faces and edges
  with where they lie, so an agent sees what it can name.

### 2. Edges a boolean makes

Where a via meets a plate, the edge belongs to neither operand. It is
named by where it comes from: the two faces it joins.

*Built* (phase 8, 2026-12-19), on the boolean itself rather than as a
node of its own:

```json
{ "kind": "boolean", "name": "board", "operation": "subtract", "material": 1,
  "bevels": [ { "between": ["plate.z_max", "vias/via.side"], "fillet": "0.2" } ] }
```

- Faces keep their origin through booleans, so `between` names the same
  edge however the operands move: each face is an operand's path from
  the boolean and a face of its shape. Every copy of a copied operand
  counts, so one bevel rounds the rims of an array of holes.
- A bevel whose faces are missing, parallel or meet in no edge of the
  boolean is an issue on that node, not a failed rebuild.
- **No kernel**: the choice fell on computing bevels in the point test
  the solvers already use. Near the edge each face gives a signed
  distance; a fillet takes away (or, in a hollow corner, adds) what lies
  past the ball rolled between the faces, a chamfer what lies past the
  plane through the points its size from the edge. Probes a hair either
  side of the edge say which quadrant the boolean fills there, so the
  bevel acts only where the faces really make its edge. Facets of the
  bevel's surface come from the same geometry, so surface monitors and
  the conformal walls see the rounded edge.
- It covers flat faces meeting at any angle, and a cylinder's side
  across a flat face (plates, holes, bosses). Two curved faces, a cone's
  side, a cylinder meeting a face along its axis and a cylinder
  stretched out of round are refused with that reason. Filters such as
  `{ "along": "z" }` are left for later.

## Meshes

*Built* (phase 7, 2026-12-19): `{ source, material, scale? }`, the
triangles kept in the project's `meshes` by the hash of their numbers,
as boards keep their files, so ASCII and binary copies of one mesh are
one entry. STL is read in-house, vertices shared where equal.

- The model gives a mesh as a body of its own, its triangles in the
  file's numbers and its transform taking them to meters, the scale
  included; it is an operand of booleans like any solid.
- A point is inside by the crossings of three rays, along x, y and z,
  from it: each counts the triangles over its line, which a grid of
  cells across the other two axes finds. A ray that passes within a
  hair of an edge moves aside by a hair and tries again; the parity
  most rays agree on wins. A point on a triangle is inside.
- A mesh whose edges do not each join two triangles turned opposite
  ways bounds no solid: it is an issue on the node, and fills nothing.
- Facets for surface results are its own triangles.

## KiCad boards

The common case: a circuit with an on-board antenna, laid out in KiCad,
simulated here, changed in KiCad, simulated again.

*Since 2026-12-24 a board opens into layer, net, vias and part nodes in
place of `leave_out`, `components`, `dielectrics` and `stackup`: see
[A board as a node tree](board-tree.md).*

```json
{ "kind": "board", "name": "board", "source": "rf.kicad_pcb",
  "copper": "sheets", "region": { "min": { ... }, "max": { ... } },
  "nets": { "leave_out": ["USB_D+", "USB_D-"] },
  "components": "lumped" }
```

- **The board file itself** (`.kicad_pcb`, KiCad 6 and later), not
  Gerbers or STEP: it has the stackup (each layer's thickness, εr and loss
  tangent), tracks and arcs, filled zones, pads, vias, the outline
  (`Edge.Cuts`), nets, footprints with their values, and a UUID on each
  item.
- **A copy in the project.** The project keeps the board's content (by
  hash), so it runs the same anywhere. *Re-import* (a button,
  `POST …/reimport` with new content or the path again) replaces it; an
  agent sends the file's new text.
- **Generated children**, read-only in shape:
  - per dielectric layer a solid: the outline extruded through the
    layer, its material made from the stackup (`FR4 εr 4.5`, reused
    across layers alike);
  - per copper layer a group, holding per net a sheet set (or a solid of
    the copper's thickness with `"copper": "solids"`): tracks as paths,
    zones' filled polygons, pads;
  - vias as tubes or rods from their first copper layer to their last,
    drills without plating as holes through the board.
- **Overrides survive re-import**: turning off a net or a layer, another
  material, a cropped `region` are stored on the board node, keyed by net
  and layer names and by KiCad's UUIDs, and applied to what the file
  gives. An override whose target is gone is an issue.
- **Components**: left out by default. With `"components": "lumped"` a
  two-pad footprint whose simulation fields (`Sim.Device`, `Sim.Params`)
  or value (`10pF`, `2.2nH`, `0R`) say R, L or C becomes a
  [lumped element](lumped-elements.md) between its pads, named by its
  reference (`C12`); a footprint with an S-parameter file becomes a
  [Touchstone block](touchstone-blocks.md). The rest are listed as info.
- **Sizes**: boards hold thousands of tracks. A copper layer's sheets are
  tested through a spatial index of their polygons; nothing is merged
  for the solvers.
- **Later**: ODB++ and IPC-2581 for other EDA tools, through the same
  node with another `source` kind.

*Built* (phase 6, 2026-12-19), simpler than the above in places:

- The node keeps no generated children: its pieces are made when the
  model is, from the file it names by hash (`source`), so a board of
  thousands of tracks is one node. Its settings are `copper` (a
  material), `dielectrics` (each dielectric layer's material, by name),
  `leave_out` (layers and nets by name) and `components`; they are kept
  by name, so they survive a re-import.
- Import (`POST …/geometry/boards`) reads the file in-house (an
  s-expression parser, no package) and refuses what does not read.
  Dielectric materials are named by the stackup's material (`FR4`,
  `FR4 2` for another FR4 of other values; the loss tangent at 1 GHz,
  which KiCad does not give) and reused by that name and values; until
  2026-12-23 the name also carried εr and tan δ, which went stale once
  they were parameters. Re-import is `PUT …/geometry/{node}/board`.
- Board parameters (2026-12-23): the import picks which of the file's
  values become `pcb_` parameters (dielectric and copper thicknesses,
  dielectric εr and tan δ); the thicknesses override the file's through
  the node's `stackup`, applied to a copy of the stackup before anything
  reads heights, so dielectrics, copper, holes and pad anchors agree. A
  re-import updates the parameters still holding plain numbers and can
  add or remove kinds; deleting a used parameter offers to put its value
  in its place ([parameters](../project/parameters.md)).
- The board sits as KiCad draws it seen from above, y turned up, its
  bottom copper at z = 0, in millimeters: a pad keeps KiCad's x and the
  negative of its y, and the node's transform moves the whole board.
- Copper is sheets only, PEC unless the node says otherwise; copper
  solids (`"copper": "solids"`) and the cropped `region` wait. Plated
  holes are copper rods; holes without plating, and the cutouts, are
  holes in every dielectric layer.
- Pads anchor as `J1.1`, at the center of their topmost copper, and
  `J1.1@In1.Cu` drops that point to a copper layer, in place of
  `down_to`. Components are elements anchored to their pads, in the
  board node; a 0 Ω resistor is 1 mΩ, as an element needs a value.
  Touchstone blocks for components wait.
- Files no board uses are kept while the project is open, so undo can
  bring a deleted board back, and are not saved.

## Anchors

Ports, elements, sources and outputs are placed in global coordinates
today, so a feed does not move with its antenna and a port cannot say
"at pad J1.1". An **anchor** is a point given by the geometry:

```json
{ "name": "feed", "kind": { "type": "discrete_port",
  "position": { "anchor": "board/J1.1" },
  "end": { "anchor": "board/J1.1", "down_to": "In1.Cu" } } }
```

- A point may be an anchor: a pad (`board/J1.1`, its center on its copper
  face), a node's named face center or vertex (`antenna/arm.end`), or a
  node's local point (`{ "in": "antenna", "x": …, … }`), moved by every
  transform above that node.
- `down_to` drops a point along the normal to a copper layer, for the
  usual feed from a pad to the ground plane below.
- Elements and outputs may also sit in groups (`parent`), their points
  in the group's frame, so arrays and symmetry nodes repeat them
  ([arrays](arrays.md)).
- **A gap** between two named faces places a lumped element across
  it: `{ "gap": ["arm.end", "ring.inner"] }` runs from the nearer point
  of the first to the second, so a load stays in its gap when the cell's
  sizes change.

*Built* (phase 4a, 2026-12-19): `array`, `mirror`, `polar` and
`symmetric` nodes, with Cₙ, Cₙᵥ (n = 2 … 8) and Cs about an axis,
chosen first; D₂ₕ, D₄ₕ and Oₕ wait. Arrays take a count and a step
vector per direction, chosen over a pitch per axis, so triangular and
oblique lattices need nothing more. The model lists every copy node as
`copies`, each copy a map of space, rather than a group, axis and
domain alone; a solver checks the rest itself, as above. Elements copy
with their node; excitations and outputs stay in the first copy with a
warning, as copying ports needs ports, setups and results to tell
copies apart, which comes with the `$i` index variables (phase 4b).
Glide and screw symmetry wait for those too.

*Built* (phase 4b, 2026-12-19): `$i`, `$j` and `$k` of the nearest
array and `$n` of the nearest mirror, polar or symmetric node, an inner
node hiding an outer one of its kind, chosen over indices named per node.
They may be used in geometry fields and elements' values; materials stay
shared, so a graded material waits. The model evaluates each copy at
update; a solver's runtime folds a copy's indices into its programs as
constants, sharing every entry that uses none, so graded copies cost no
evaluation at run time beyond what time-varying values already do. A
node whose contents use its indices is a `pattern` in the model's list.
Ports and outputs that copy are phase 4c.

*Built* (phase 4c, 2026-12-19): outputs copy with their node, each
copy's results keyed by its number; excitations copy when the node says
`excitations: "copy"`, covering every placed excitation rather than
ports alone, chosen so a source array needs nothing more. A terminal
carries the copy as a flat number, chosen over an index path for short
keys and dataset names (`e0c5m1`); people see the path, `feed[1,2]`. A
drive of a copied excitation drives every copy, its fields graded by
the copy's indices, chosen over a drive per copy, so beam steering is one
drive; `copy` picks one.

### Loads in cells

Reactive loads are what tune a metasurface or an antenna element, and
they come per cell:

- A lumped L, C, RLC or varactor in a repeated group repeats with it,
  named by its copy (`load[2,3]`).
- Its value may use the copy's index: `C = 0.2 pF + $i · 0.05 pF` grades
  a phase-gradient surface; `C(t − $i τ)` codes it in space and time,
  as the [time-varying](time-varying-dispersion.md) elements allow.
- Under a symmetry node, loads copy as the geometry does; a load whose
  value uses `$k` makes the node a pattern, as any child does.
- Anchors are resolved at model update, so the model and the solvers
  keep plain points.

*Built* (phase 2, 2026-12-19), simpler than the above: a point's
`anchor` names a node and a feature (`{ "node": "cell/arm", "at":
"x_max" }`), its coordinates offsets in the node's frame; `parent` puts
an element, excitation or output in a node; `"gap": true` spans an
edge between two flat faces. Pads and `down_to` wait for the KiCad
boards. Shapes that must lie along the axes accept turns by multiples
of 90° only, as an issue at update. The [geometry](../project/geometry.md#anchors)
page has the details.

## For agents

- `GET /geometry/tree` returns the whole tree, nested, with every node's
  id and path.
- `POST /api/projects/{id}/edits` applies a list of creates, patches,
  moves and deletes atomically, as one undo step; `?dry_run` checks it
  and returns the issues it would raise. *Built* as
  `POST /geometry/edits` with `dry_run` in the body: the batch covers the
  geometry; other sections' batches can join it later.
- Any input that takes a node id takes its path too.
- `GET /geometry/at?x=…&y=…&z=…` names the node and material at a point,
  as the solvers would see it: the simplest check that a model is what
  was meant.
- `GET /geometry/{node}/topology` lists named faces and edges with
  where they lie. *Built* as `GET /geometry/{node}/anchors`: the origin and every
  feature, where they are now, and which are flat faces.

## Tags

Decided on 2026-12-20. A group gathers nodes in one place of the tree;
a tag gathers them across it, for what a variant switches together: a
radome, every feed, a board's ground net.

- **Free strings on nodes**, nothing declared: a tag exists while a node
  carries it. Only geometry nodes carry them; elements, excitations and
  outputs are switched one by one.
- **A group's tag covers what is in it**, as disabling a group does.
- **A board's layers and nets are tagged nodes**: its import tags them
  `layer:` and `net:` and the names in its file ([A board as a node
  tree](board-tree.md)); at first they were tags with nothing stored,
  reaching a `leave_out` list on the board.
- **What uses them:** a setup's `disabled.tags`, expanded where the
  model resolves what a setup leaves out; enabling or disabling a tag,
  which sets `enabled` on the nodes that carry it (what is in them
  follows; a child disabled on its own stays so); and listing by tag.
- The GUI fetches the boards' tags from the editor, again only when a
  board's file changes; the nodes' own come with the project.

## In the GUI

- The geometry list becomes a tree with the node kinds' icons; dragging
  a node into a boolean makes it an operand.
- A boolean's operands draw as outlines while it is selected; the result
  draws from the facets the editor computes (the
  [surface](surface-currents.md) facets, kept where they bound the
  result), so the GUI needs no CSG package. *Built:* the 2D canvas draws
  a boolean with SVG masks, one per node of it, and the 3D view with
  three-bvh-csg, chosen on 2026-12-19 over facets from the editor: no
  round trip while dragging, and solid faces rather than a triangle
  soup. Result views find the structure at each point from the same
  tree. Nodes are combined from a selection (Ctrl-click) with union,
  subtract or intersect.
- Bevels list their edges by name; the 3D view highlights the edges a
  bevel or filter selects as it is edited.
- A board shows by layer, with toggles per layer and net, and the 2D
  canvas can show one copper layer from above to place ports on pads.
- Dragging in 3D, cuts and gizmos have their own page, to come.

## In the solvers

- The model gives each top-level solid, boolean or mesh as **one entry**
  with its material: a tree of operations over leaf shapes, each with its
  composed transform. `contains` walks it, culling by bounding boxes.
- **Sheets** are a list of their own: plane, outline (or indexed outline
  set), material. **Wires** likewise: their edges and radius.
- **Symmetry nodes** expand into their copies, and the model lists each
  symmetry that holds, for solvers that reduce by it.
- Facets for surface results come from the leaves, kept where they lie
  on the result's boundary.
- The mesher takes lines from leaf features as today, and every sheet's
  plane.

## Phases

1. **Nodes and booleans**: one id space, the node kinds group, solid and
   boolean, the batch edits and paths, the flattened model with operation
   trees in the 2D and 3D FDTD, the GUI's tree.
2. **Anchors and loads**: anchors on named faces, pads and gaps;
   elements, ports and outputs in groups. *Done*, but pads, which come
   with the boards.
3. **Shapes**: (a) arcs, holes and paths in profiles, profile corner
   bevels, tapers: *done*; (b) cones, tori, revolves, bevels of box
   edges with blended corners: *done*.
4. **Symmetry and arrays**: (a) `mirror`, `polar`, `symmetric` and the
   [array](arrays.md) node, elements that copy, the model's list of
   copy nodes: *done*; (b) `$i`, `$j`, `$k`, `$n` in expressions, so
   copies and their loads grade: *done*; (c) ports and outputs that copy,
   with terminals and results by copy: *done*. Reducing runs by them is
   the solvers' step after.
5. **Sheets and wires** in the 2D and 3D FDTD, CPU and GPU: *done*.
6. **KiCad boards**: the stackup, copper, vias, overrides, re-import,
   components as lumped elements: *done*.
7. **Meshes**: STL import: *done*.
8. **Bevels of boolean edges**, in the point test, no kernel: *done*.

## Not proposed

- **A timeline of features** as the data: decided against on
  2026-12-19. The edit log already gives undo and redo, and can show as a
  history.
- **Edges by index**: they break when anything before them changes.
- **Gerbers** for boards: they lose the stackup and the nets.
- **Symmetry as a setting** the user asserts: a tree that states it
  cannot be contradicted by the geometry, and the solver checks the rest.
- **Merging copper polygons** for the solvers: an indexed set tests
  points as fast, and keeps each track's identity for overrides.

## To decide

- Whether a boolean's result may take several materials (each operand
  its own, intersections the later's), or one as proposed.
- The kernel for phase 8, when it comes.

