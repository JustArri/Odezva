# Geometry tree

Status: proposed on 2026-12-19, to review. It replaces the geometry of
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
  with it.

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
├── solid   { shape, material, bevels? }           a shape filled with a material
├── boolean { operation, material, operands }      union, subtract or intersect
├── sheet   { axis, at, profile, material }        a conductor of no thickness
├── array   { counts, steps }                      repeats its children ([arrays](arrays.md))
├── mesh    { source, material, scale? }           a triangle mesh (STL), closed
├── board   { source, ... }                        a KiCad board, its contents generated
└── bevel   { of, edges, fillet | chamfer }        edges a boolean makes (phase 7)
```

- **One kind of id** for all nodes, replacing separate object and group
  ids, so a reference never needs to say what kind it points at. Ids
  stay stable for the node's life; names may change.
- **`solid`** is today's object. **`group`** is today's group.
- Nodes are stored flat with `parent` and `index`, as today, so a script
  addresses any node directly; `GET /geometry?tree` gives the nested
  view, which the GUI's tree list and an agent's first read use.
- **Order**: among siblings the later wins, as today. A group's place
  orders everything in it.
- Stored formats stay at version 1 until the first release; projects
  saved before the change are read as solids and groups.

### Booleans

```json
{ "kind": "boolean", "name": "cavity", "operation": "subtract", "material": 1,
  "operands": [
    { "kind": "solid", "name": "block", "shape": { "type": "box", ... } },
    { "kind": "solid", "name": "bore",  "shape": { "type": "cylinder", ... } } ] }
```

- `union`, `subtract` (the first operand less the others) and
  `intersect`. Operands are nodes of their own (solids, booleans, meshes,
  groups of them), with names and transforms, edited like any node.
- **Operands have no material**: the boolean's material fills the
  result. A `material` on an operand is refused.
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
  `"corners": { "2": { "fillet": "1" } }` on a polygon. That covers the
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

```json
{ "kind": "bevel", "of": "board_body", "fillet": "0.2",
  "edges": { "between": ["plate.z_max", "via.side"] } }
```

- Faces keep their origin through booleans, so `between` names the same
  edge however the operands move.
- Filters narrow what a name matches: `{ "along": "z" }`,
  `{ "within": { "min": …, "max": … } }`, `"convex"`. A bevel whose
  edges match nothing is an issue on that node, not a failed rebuild.
- **Needs a B-rep kernel** to compute. Its result is tessellated into a
  triangle mesh and goes the way imported meshes go, so solvers never
  see the kernel. Which kernel (OpenCascade, or a Rust one such as
  truck or Fornjot) is decided then; until then the node is refused
  with that reason.

## KiCad boards

The common case: a circuit with an on-board antenna, laid out in KiCad,
simulated here, changed in KiCad, simulated again.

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
  in the group's frame, so arrays repeat them ([arrays](arrays.md)).
- Anchors are resolved at model update, so the model and the solvers
  keep plain points.

## For agents

- `GET /geometry?tree` returns the whole tree, nested, with every node's
  id and path.
- `POST /api/projects/{id}/edits` applies a list of creates, patches,
  moves and deletes atomically, as one undo step; `?dry_run` checks it
  and returns the issues it would raise.
- Any input that takes a node id takes its path too.
- `GET /geometry/at?x=…&y=…&z=…` names the node and material at a point,
  as the solvers would see it: the simplest check that a model is what
  was meant.
- `GET /geometry/{node}/topology` lists named faces and edges with
  where they lie.

## In the GUI

- The geometry list becomes a tree with the node kinds' icons; dragging
  a node into a boolean makes it an operand.
- A boolean's operands draw as outlines while it is selected; the result
  draws from the facets the editor computes (the
  [surface](surface-currents.md) facets, kept where they bound the
  result), so the GUI needs no CSG package.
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
  set), material.
- Facets for surface results come from the leaves, kept where they lie
  on the result's boundary.
- The mesher takes lines from leaf features as today, and every sheet's
  plane.

## Phases

1. **Nodes and booleans**: one id space, the node kinds group, solid and
   boolean, the batch edits and paths, the flattened model with operation
   trees in the 2D and 3D FDTD, the GUI's tree.
2. **Shapes**: arcs, holes and paths in profiles, cones, tori, revolves,
   tapers; bevels of named edges and profile corners.
3. **Sheets** in the 2D and 3D FDTD, CPU and GPU.
4. **Anchors**, and elements and outputs in groups.
5. **KiCad boards**: the stackup, copper, vias, overrides, re-import,
   components as lumped elements.
6. **Meshes**: STL import.
7. **Bevels of boolean edges**, with a kernel chosen then.

## Not proposed

- **A timeline of features** as the data: decided against on
  2026-12-19. The edit log already gives undo and redo, and can show as a
  history.
- **Edges by index**: they break when anything before them changes.
- **Gerbers** for boards: they lose the stackup and the nets.
- **Merging copper polygons** for the solvers: an indexed set tests
  points as fast, and keeps each track's identity for overrides.

## To decide

- The board's content kept in the project (proposed) or only a path to
  the file.
- Whether a boolean's result may take several materials (each operand
  its own, intersections the later's), or one as proposed.
- The kernel for phase 7, when it comes.
