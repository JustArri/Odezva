# Geometry

The geometry is a tree of nodes (`geometry` in projects): **objects**,
each a shape filled with a material; **groups**, which hold nodes;
**booleans**, which fill what their children make with a material;
**copy nodes** (arrays, mirrors, polar and symmetric nodes), which hold
nodes and copy them; and the thin and imported ones, **sheets**,
**wires**, **boards** and **meshes**. All share one kind of id, carry a
transform, and say their kind in `kind`. Their design is the [geometry tree](../design/geometry-tree.md).

```
Node { kind, name, enabled?, transform?, parent?, index?, tags? } and one of
├── group   { }
├── object  { shape, material? }
├── boolean { operation, material?, bevels? }    union | subtract | intersect
├── extrude { material?, height, taper? }        its sheet swept along its axis, 3D
├── revolve { material?, axis, origin?, start_angle?, end_angle? }   its sheet turned, 3D
├── loft    { material?, twist?, origin? }      ruled between its sheets, 3D
├── array     { steps: [{ count, step }] }       on a lattice
├── mirror    { axis, origin? }                  and the image across a plane
├── polar     { axis?, origin?, count }          turned count times about an axis
├── symmetric { group, axis?, origin? }          a point group's copies of one part
├── sheet   { axis, at, profile, material?, thickness? }  a conductor of no thickness
├── wire    { path, radius, material, straight } a thin wire, 3D
├── board   { source }                         a KiCad board, holding what its import makes:
│   ├── board_layer { material, thickness? }     a layer of its stackup
│   │   └── board_net { net }                    a net's copper on a copper layer
│   ├── board_vias                               its plated holes, by net
│   └── board_parts                              its footprints
│       └── board_part                           one, named by reference
├── board   { outline, clearance? }            a board drawn here, holding yours:
│   ├── board_layer { material, copper?, thickness? }
│   │   └── board_net { net }
│   │       └── copper { shape, start?, end? }   copper on the layer: a plane shape
│   ├── board_vias
│   │   └── board_net { net }
│   │       └── via { position, drill, size, from, to }
│   └── board_parts
│       └── board_part { footprint }
└── mesh    { source, material, scale? }         a triangle mesh, such as an STL file

shape
├── box      { min, max, bevels? }               1D: a segment of z; 2D: a rectangle
├── polygon  { points: [Vertex], holes? }        2D, at least 3 points each
├── path     { points: [Vertex], width, ends? }  2D: a trace, at least 2 points
├── circle   { center, radius }                  2D
├── ellipse  { center, radii: { x, z } }         2D
└── ring     { center, inner_radius, outer_radius,
               start_angle?, end_angle? }        2D: an annulus, or a sector of one
```

3D adds solids ([below](#solids-in-3d)): `sphere`, `ellipsoid`, `cylinder`,
`cone`, `torus` and [`tube`](#tubes); a solid of any other cross-section is
a sheet in an [extrude or a revolve](#extrude-and-revolve), or sheets in a
[loft](#lofts).

```json
{ "kind": "object", "name": "slab", "material": 2,
  "shape": { "type": "box", "min": { "z": "30" }, "max": { "z": "30 + d" } } }
```

Vertex: a point, `{ x, z }`, which may also carry
`through` (a point), `fillet` or `chamfer` (lengths), or `u` (a stretch's
range).

```json
{ "kind": "object", "name": "bend", "material": 3,
  "shape": { "type": "ring", "center": { "x": "32", "z": "6" },
             "inner_radius": "4", "outer_radius": "6",
             "start_angle": "0", "end_angle": "120" } }
```

- Points give a coordinate for each axis of the project's dimension and no
  other: `{ "z": … }` in 1D, `{ "x": …, "z": … }` in 2D (see
  [Domain](domain.md#axes)). A missing or extra coordinate is refused
  (400), as in "min gives x, which 1D projects do not have".
- 1D has boxes only; other shapes are refused (400, `dimension_mismatch`).
- Lengths are constant lengths; angles constant angles in degrees. On every
  axis a box's `min` must be below its `max` (otherwise `invalid_interval`).
  Issues name fields by their path: `min.z`, `center.x`, `points[2].z`,
  `radii.x`.
- **Angles** turn +x towards +z: counterclockwise in the GUI, which draws x
  to the right and z up.
- A **ring** is whole without angles; with both it is the sector from
  `start_angle` counterclockwise to `end_angle`. One angle alone is refused
  (400). An inner radius of 0 makes a disk or a pie slice; an inner radius
  not below the outer is `invalid_shape`.
- A **polygon** lists its points in order around it, either way round; the
  last joins the first. Fewer than three points are refused (400); edges
  that cross, or no area, are `invalid_shape`. In the GUI, *Edit as text*
  takes the points pasted as lines of `x, z` (or tab-separated columns from
  a spreadsheet, or a JSON array of `[x, z]` pairs), and *Copy points*
  gives them back the same way.
- **Arcs.** A point with `through` makes the edge from the previous point
  an arc through that point, as KiCad stores arcs: start, middle, end.
  The three must not lie on a line (`invalid_shape`). On the first point
  of a path, `through` is refused, as no edge comes into it.
- **Bevels.** A polygon point's `fillet` rounds its corner with an arc of
  that radius; `chamfer` cuts it, the cut starting that far from the
  corner along both edges. Not both on one point. Both edges at the
  corner must be straight, and the bevels must fit along them: the
  issue names the edge that is too short.
- **Stretches.** A point with `u` stands for many: its coordinates are
  formulas in `$u`, and it gives the points at `$u` from `u.from` (0 when
  absent) to `u.to` (1) in `u.segments` equal steps (32; 1 to 4096), both
  ends included, joined by straight edges. An exponential flare, a spiral
  or a taper is one entry, and a parameter in it reshapes the whole curve:

  ```json
  { "x": "L * $u", "z": "w0 / 2 * exp(a * L * $u)", "u": { "segments": 64 } }
  ```

  A curve through control points reads them from a
  [table](parameters.md#tables): `"z": "spline(40 * $u, horn.x, horn.w)"`.
  `$u` is refused anywhere else. A stretch takes no `through`, `fillet` or
  `chamfer`; the point after it may bevel its own corner. Polygons, holes
  and paths take stretches, so do sheets' profiles and with them extrudes
  and revolves, and [straight wires](#sheets-and-wires); a polygon's least
  three points count its samples.
- **Holes** are polygons, with arcs and bevels too, that the outline
  leaves out: `"holes": [[{ "x": "4", "z": "4" }, …]]`. Each lies inside
  the outline, apart from the others (`invalid_shape` otherwise).
- A **path** is a trace: every point within `width / 2` of the line
  through its points. Its edges may be arcs (`through`); bends are
  round, and `ends` is `"round"` (the default) or `"flat"`, cut square to
  the line. Bevels are refused on paths. In 2D, a path's line may cross
  itself.

```json
{ "kind": "object", "name": "track", "material": 4,
  "shape": { "type": "path", "width": "0.3", "ends": "flat",
             "points": [{ "x": "0", "z": "0" }, { "x": "5", "z": "0" },
                        { "x": "8", "z": "3", "through": { "x": "7.1", "z": "0.9" } }] } }
```
- `enabled` is true when absent. A **disabled** object stays in the project
  but not in the model: it does not count for the extent, and solvers never
  see it. Use it to try a variant without deleting anything; to keep
  several variants side by side, let setups
  [leave objects out](setups.md#leaving-entities-out) instead.
- The material must exist (400 otherwise). Deleting a material a node
  uses is refused. An object or boolean at the top, or in groups only,
  needs one (a `missing_material` issue otherwise); inside a boolean it
  takes none.
- Gaps between objects are filled with the domain's background material.

## Overlapping objects

Objects may overlap. Where they do, the one later in the tree's order
wins, as in graphics editors: the list's last entry is in front. A hole is
an object of the background material placed after what it cuts.

- `index` gives a node's place among its siblings (the nodes with the
  same parent), from 0. Info always carries
  it; inputs and patches may send it to move the node, before the sibling
  now at that place. Absent, or past the end, puts the node last.
- Moving a node to another `parent` without an `index` puts it last there.
- The tree is read depth first, so a group's contents stay together in
  the group's place.
- Project files keep the order as `order`, a list of node ids; only the
  order among siblings counts. A file without one orders nodes by id.
- The model lists objects in this order, so every solver lets the last
  object containing a point decide its material.
- Any change to the tree publishes the whole geometry, as the indexes of
  siblings and the paths of what a node holds may move.

Solvers list the shapes they take (`shapes` in their
[capabilities](../solvers/capabilities.md)); a shape a solver does not take is
an `unsupported` issue for its setups.

## Solids in 3D

3D projects take solids besides boxes ([3D projects](../design/project-3d.md));
imported geometry comes as [boards](#kicad-boards) and
[triangle meshes](#triangle-meshes).

```
sphere    { center, radius }
ellipsoid { center, radii: { x, y, z } }
cylinder  { start, end, radius }                  a rod between two points
cone      { start, end, radius, end_radius }      a frustum
torus     { center, axis, radius, tube_radius }
```

- A **cone** runs from `start` (of `radius`) to `end` (of `end_radius`);
  either radius may be 0, for a point.
- A tube is a cylinder [shelled](#offset-and-shell) inward and open at
  both ends; a hollow cone is the same, or a subtract of two cones when
  the bore tapers differently from the outside.
- A **torus** is a tube of `tube_radius` around a circle of `radius`
  about `axis` through `center`. The tube must not cross the axis
  (`tube_radius` up to `radius`).

## Tubes

A **tube** is every point within `radius` of a line through its points
in 3D: a thick wire, a bent rod, a pipe or a helix. It is the 3D
counterpart of a 2D `path`.

```
tube { points: [Vertex], radius, ends? }      3D
```

```json
{ "kind": "object", "name": "helix", "material": 1,
  "shape": { "type": "tube", "radius": "0.8",
             "points": [{ "x": "r * cos(8 * PI * $u)", "y": "r * sin(8 * PI * $u)",
                          "z": "h * $u", "u": { "segments": 64 } }] } }
```

- Points are `{ x, y, z }`; the line needs two at least, after
  stretches. A point takes **`through`**, an arc from the previous point
  through that point, as in 2D; **`u`**, a stretch, so a helix or a
  spiral is one entry; and **`fillet`**, which rounds the line's corner
  there with an arc of that radius, a pipe's bend radius. Both edges at
  a fillet must be straight, and the fillet must fit them. `chamfer` is
  refused.
- A line whose last point is its first is a **ring**; its closing corner
  takes its fillet on its first point.
- **`ends`** is `"round"` (the default) or `"flat"`, cut square to the
  line; a ring has none. Corners without a fillet are round on the
  outside, a sphere at the joint.
- **Offset and shell act on the radius**: an offset of `d` is the same
  line with radius `radius + d`, and a shell's wall lies between two
  radii. Its open faces are `start` and `end` when its ends are flat. A
  coaxial line with a bend is a tube shelled `in`, open at both ends,
  around a thinner tube on the same points.
- A line whose parts, not neighbors along it, come within `2·radius` of
  each other is a `tube_crossing` warning: its inside is then where the
  pieces overlap, and offsets and shells of it are not exact there.
- **Anchors**: `start` and `end` at the line's ends, their normals along
  the line, outward; `middle` halfway along it by length, its normal
  along the line; and `center`. A wire's are the same, so a port that
  fed a wire feeds the tube that [replaces it](#sheets-and-wires).
- In 2D a tube is refused: a path is the 2D one.

## Extrude and revolve

An **extrude** or a **revolve** node fills the solid its one child, a
[sheet](#sheets-and-wires), sweeps: the sheet is its profile, any plane
shape, drawn where it lies. The node holds the material; the sheet takes
none, no thickness and no transform of its own (the node's transform
moves both). A sweep without one sheet in it, or a sheet with no
material outside one, is an issue.

```
extrude { material, height, taper? }                       3D
revolve { material, axis, origin?, start_angle?, end_angle? }
```

- An **extrude** pushes its sheet `height` (positive) along the sheet's
  axis. Its `taper`, an angle in degrees, leans the sides in by that
  angle as it rises (out when negative), as etched sidewalls or a horn's
  flare: a point at height h is inside when it lies at least h·tan(taper)
  inside the profile, so straight sides stay flat and corners become
  rounded where they move out. It must lie between −90° and 90°, and an
  ellipse profile that is not a circle takes none.
- A **revolve** turns its sheet about the line along `axis`, which must
  lie in the sheet's plane, through `origin` where that crosses the
  plane (0 when absent): only the origin's coordinate along the plane's
  other axis matters. The sheet must lie on one side of the line
  (`invalid_shape` otherwise). Whole without angles; with both, it
  sweeps from `start_angle` to `end_angle`, counted from the sheet, a
  positive angle turning it towards its own axis.

A script makes one in one request, the sheet in `children`:

```json
{ "kind": "revolve", "name": "horn", "material": 1, "axis": "z",
  "origin": { "x": "0" },
  "children": [ { "kind": "sheet", "name": "profile", "axis": "y", "at": "0",
                  "profile": { "type": "polygon", "points": [
                    { "x": "2", "z": "0" }, { "x": "3", "z": "0" },
                    { "x": "8", "z": "20" }, { "x": "7", "z": "20" }] } } ] }
```

## Lofts

A **loft** node fills the solid ruled between its children, two or more
[sheets](#sheets-and-wires): between two sheets next in height, each
point of the one runs straight to the matching point of the other. As
for an extrude, the loft holds the material, and its transform moves it
all; the sheets take none, no thickness and no transform of their own (a
sheet's material or thickness is warned of as unused).

```
loft { material, twist?, origin? }                         3D
```

```json
{ "kind": "loft", "name": "transition", "material": 1,
  "children": [
    { "kind": "sheet", "name": "waveguide", "axis": "z", "at": "0",
      "profile": { "type": "box", "min": { "x": "-a/2", "y": "-b/2" },
                                  "max": { "x": "a/2", "y": "b/2" } } },
    { "kind": "sheet", "name": "round", "axis": "z", "at": "L",
      "profile": { "type": "circle", "center": { "x": "0", "y": "0" },
                   "radius": "r" } } ] }
```

- The sheets lie across **one axis** at **rising `at`**, in the tree's
  order. A **copy node** among them counts as its copies, in order, each
  with its own values, so an array of sheets whose radius is
  `spline($i, t.key, t.value)` over a [table](tables.md) makes a smooth
  horn. Its copies may only move along the axis.
- **Points match one to one**, as written. Each profile becomes its
  edges: a box (without bevels) its four sides from `min`,
  counterclockwise; a circle four quarter arcs from its lower left, where
  a box starts; a polygon its sides, arcs, fillets and chamfers, with its
  stretches sampled. Every sheet needs as many edges, and as many holes
  with as many edges each. A profile drawn clockwise is turned around,
  keeping its first point.
- **Arcs**: each edge's start, middle and end run straight from sheet to
  sheet, and at every height the edge is the arc through the three, or a
  line where they lie on one. A box lofted into a circle rounds its sides
  as it goes.
- An ellipse, a ring or a path can't be a profile: an ellipse is not made
  of arcs (draw it as a polygon with a stretch), a ring has no single
  outline, a path none at all.
- **`twist`**, in degrees, turns the profiles about the line along the
  axis through `origin` (0 when absent; only its two coordinates across
  the axis count), evenly from none at the first sheet to `twist` at the
  last. A twisted waveguide is a loft of two equal rectangles with
  `twist: "90"`.
- Anything else in it, fewer than two sheets, sheets across different
  axes, heights that don't rise or edges that don't match are
  `invalid_shape` issues, naming the sheet and the counts.
- A loft's sides have no distance in closed form, so an
  [offset or a shell](#offset-and-shell) of one is refused; a loft's walls
  are a subtract of two lofts. The server draws its surface.

## Box bevels

**Box bevels** round or cut a box's edges: in 3D any of its twelve, in
2D its four corners (the edges along y). `bevels` lists them, each a
`fillet` (a radius) or a `chamfer` (how far the cut starts from the
edge along both faces) and the `edges` it applies to:

```json
{ "type": "box", "min": { "x": "0", "y": "0", "z": "0" },
  "max": { "x": "20", "y": "10", "z": "5" },
  "bevels": [ { "edges": ["all"], "fillet": "1" },
              { "edges": ["x_max·z_max"], "chamfer": "0.5" } ] }
```

- An edge is named by its two faces, in either order: `x_max·z_max`. A
  face name, `y_min`, names all its edges; `all` names every edge. A
  later bevel replaces an earlier one on the same edge.
- Where three fillets of one radius meet, the corner is a ball's
  octant. Otherwise beveled edges meeting at a corner end where their
  cuts meet; none is refused.
- Two bevels on opposite edges of a face must fit its width together
  (`invalid_shape` names both edges otherwise). 1D boxes take none.
- A box as a sheet's profile names its edges in the sheet's own axes:
  `y_max·z_min` for a sheet across x.

## Transforms

```json
"transform": { "translate": { "x": "10", "z": "0" }, "rotate": "30",
               "scale": { "x": "2" }, "origin": { "x": "5", "z": "5" } }
```

A transform scales a shape about `origin`, rotates it about the same
point, then translates it: a point p goes to
`translate + origin + R·S·(p − origin)`. Every part is optional and
absent means none: `{}` (or no `transform`) is the identity, a missing
`origin` is (0, 0), a missing scale axis is 1.

- Lengths are constant lengths in the project's unit, `rotate` a constant
  angle in degrees, counterclockwise as everywhere; scales are constant
  and dimensionless, not 0. A negative scale mirrors.
- Points give the project's axes, as shape points do. 1D projects
  translate and scale along z, and cannot rotate (400,
  `dimension_mismatch`).
- `PATCH` replaces the whole transform; send `{}` to clear it.
- The shape's own coordinates stay as written: a box keeps its `min` and
  `max`, and the transform says where it goes.

## Names and paths

A node's name is unique among its siblings and has no `/`. Its **path** is
the names from the top joined by `/`, as `board/top/patch`; info carries
it. Wherever a request names a node, as `parent` or in a batch, it takes
an id or a path.

## Groups

Groups make the geometry a tree. A node names the group or boolean it is
in by `parent` (absent at the top). The tree is stored flat, so every id
stays stable and scripts address any node directly.

- A group's transform applies to everything in it, after their own
  transforms, and the groups above it apply theirs in turn; a
  [top-level](#placing-nodes) node leaves them. The model
  gives each object one composed map (a 3 × 3 matrix and an offset in
  meters), so solvers never see the tree.
- A disabled group takes everything in it out of the model.
- A group's place in its parent's list orders everything in it against
  the group's siblings.
- A parent must exist and hold nodes: an object holds none, and nothing
  goes inside itself or a node in it (400).
- Deleting a node that holds anything is refused (409, `in_use`, listing
  what it holds) unless the request says `?with_contents=true`. The GUI
  deletes the contents with it, as one undoable step.

## Tags

A node's `tags` group it with others across the tree, where a group
gathers them in one place: `["radome"]`, `["feed", "metal"]`.

```json
{ "name": "radome", "kind": "group", "tags": ["radome"], "children": [ … ] }
```

- A tag is free text: 1 to 64 characters, no space at either end and no
  control characters; a node lists each once. Nothing declares a tag: it
  exists while some node carries it. `tags` in a patch replaces them all.
- A tag on a group or boolean covers what is in it, and a node's tags
  cover the elements, excitations and outputs that sit in it.
- Elements, excitations and outputs take `tags` of their own too, with
  the same rules.
- A [board](#kicad-boards)'s import tags its layer nodes with `layer:`
  and the layer's name (`layer:F.Cu`, `layer:dielectric 1`), and its
  net nodes with `net:` and the net's (`net:GND`, `net:/RF`), so one
  tag reaches a net on every layer and in the vias.
- `GET …/geometry/tags` lists each tag with the nodes that carry it, and
  the `elements`, `excitations` and `outputs` that do;
  `GET …/geometry?tag=radome` lists the nodes of a tag and what is in
  them.
- `POST …/geometry/tags/enabled` with `{ "tag": "radome", "enabled":
  false }` disables the nodes, elements, excitations and outputs that
  carry it, and what is in a node follows. It answers what it changed:
  `{ nodes, elements, excitations, outputs }`.
- A [setup](setups.md#leaving-entities-out) leaves a tag out of its model
  alone with `disabled: { tags: ["radome"] }`.

In the GUI, a node's or load's **Tags** field takes them separated by
commas, and the tree shows them beside its name. The **Tag** picker above
the tree dims every row but those of a tag, with **Enable** and **Disable** for
them, each one undoable step.

## Booleans

```json
{ "kind": "boolean", "name": "iris", "operation": "subtract", "material": 1,
  "children": [
    { "kind": "object", "name": "bar",
      "shape": { "type": "box", "min": { "x": "0", "z": "28" }, "max": { "x": "20", "z": "32" } } },
    { "kind": "object", "name": "window",
      "shape": { "type": "circle", "center": { "x": "10", "z": "30" }, "radius": "3" } } ] }
```

A boolean's children are its **operands**, in the tree's order: `union`
fills where any is, `intersect` where all are, `subtract` where the first
is and none of the others.

- The boolean's material fills the result; operands take none. An
  operand with a material of its own gets an `unused_material` warning,
  so dragging a filled object into a boolean works, and clearing it
  silences the warning.
- A group among the operands counts as the union of what it holds; a
  boolean among them is combined first. Transforms apply as anywhere in
  the tree.
- A hole cut by `subtract` shows **whatever is under it** in the tree's
  order, which a later vacuum object cannot: a bore through a dielectric
  on a ground plane shows the ground plane.
- A boolean keeps the faces it shares with what it cuts, as the same
  shape built without the cut would, and drops faces of no thickness,
  as where two operands only touch: the model takes the closure of the
  result's inside. A bar with a window subtracted runs exactly as the
  two plates around the window.
- Disabled operands are left out. A boolean with nothing to combine, or
  a subtraction whose first operand is disabled, fills nothing (an
  `empty_boolean` warning).
- Solvers that take booleans say so in their capabilities (`booleans`);
  the 2D and 3D FDTD do, the 1D FDTD does not. The model gives each
  boolean as one entry, an operation over its operands with their
  composed transforms.

### Bevels of the edges a boolean makes

In 3D a boolean's `bevels` round (`fillet`, a radius) or cut (`chamfer`,
a length along each face) an edge where two of its operands' faces meet,
such as the rim of a hole drilled through a plate or the foot of a post
standing on it:

```json
{ "kind": "boolean", "name": "board", "operation": "subtract", "material": 1,
  "bevels": [
    { "between": ["plate.z_max", "hole.side"], "fillet": "0.3" },
    { "between": ["plate.z_min", "holes/hole.side"], "chamfer": "0.2" } ] }
```

- Each face is an operand's path from the boolean, through groups and
  copy nodes, then a face of its shape: a box's `x_min` … `z_max`, a
  cylinder's `side`, `start` and `end`, a cone's or an
  extrusion's `start` and `end`. Every copy of a copied operand counts.
- Flat faces meet at any angle; a cylinder's side meets a flat face
  across its axis. Other pairs are refused with the reason.
- A convex edge loses material, a hollow one (where a post stands on a
  plate) gains it, filled with the boolean's material.
- A bevel whose faces are missing, parallel or make no edge of the
  boolean is an issue on the boolean. `PATCH` with `bevels` replaces the
  list; the sizes are expressions and may use `$i` in copies.
- `GET /geometry/{node}/surface` gives the boolean's surface as the
  bevels shape it, in the project's length unit, and the issues of its
  bevels; the GUI draws beveled booleans from it, but one that is itself
  an operand of another boolean without its bevels.

A box's own edges are beveled on the box (its `bevels`); a boolean's
bevels are for edges no single shape has.

**CST** keeps transforms in its history list and groups solids by
component. We store transforms on the nodes instead, so a project stays a
plain document that scripts read and write without replaying a history;
the composed maps in the model are what a history replay would give.

## Offset and shell

An **offset** grows its one child by `distance`, or shrinks it when the
distance is negative. A **shell** keeps a wall of `thickness` along its
one child's surface. The child is a solid, a group, a boolean, a copy
node or another offset or shell:

```json
{ "kind": "shell", "name": "guide", "material": 1,
  "thickness": "1", "side": "out", "open": ["z_min", "z_max"],
  "children": [
    { "kind": "object", "name": "air",
      "shape": { "type": "box", "min": { "x": "0", "y": "0", "z": "0" },
                 "max": { "x": "22.86", "y": "10.16", "z": "40" } } } ] }
```

```
offset { material, distance }                one child, grown or shrunk
shell  { material, thickness, side, open? }  one child, a wall along its surface
```

| `side` | Wall | Same as |
|---|---|---|
| `in` | inside the surface: the outside sizes stay | the child less the child shrunk by `thickness` |
| `out` | outside the surface: the inside sizes stay | the child grown by `thickness` less the child |
| `centered` | half each way | grown by half less shrunk by half |

- **Growing rounds** convex edges and corners with radius `distance`,
  as an etch or a plating does: a box grown by 1 has edges that are
  quarter cylinders of radius 1. **Shrinking** keeps convex edges sharp
  and rounds hollow ones. In 2D an offset moves a profile's outline, in
  1D both ends of an interval.
- `side` is required, so that no script gets a wall on a side it didn't
  mean. `distance` and `thickness` are length expressions, so they may
  be parameters, swept or optimized: `"distance": "etch"`.
- **`open`** names faces of the child left without a wall: the wall
  stops flush with the face, and the hole runs through it. A waveguide
  is its air shelled `out` and open at both ends, so its inner sizes are
  the box's; a radome is its outer form shelled `in`. Open faces are
  flat faces or caps of the child's own shape: a box's six faces,
  `start` and `end` of a cylinder, a cone, an extrusion or a tube with
  flat ends, and of a revolve of less than a whole turn. Another name, or a child that is
  not one such shape, is an `invalid_shape` issue naming the faces it
  has.
- **Exact or refused.** Growing works through unions, shrinking through
  intersections and subtracts (whose first operand shrinks while the
  rest grow); an offset of an offset adds up while the signs agree.
  Anything else, such as growing an intersection, or an offset or a
  shell of a beveled shape, is an `unsupported` issue on the node: the
  result would not be the offset.
- The node holds the **material**, as a boolean does; its child takes
  none (an `unused_material` warning otherwise). Inside a boolean an
  offset or a shell is an operand like any other.
- A shrink that leaves nothing is an `empty_boolean` warning and fills
  nothing. A wall that reaches through the whole child, as 0.5 inward
  on a slab 0.8 thick, is a `thick_wall` warning: the shell fills the
  child whole.
- **Anchors**: besides its bounds, an offset or a shell has its child's
  features, each moved out along its normal by as far as the outer
  surface moved: `distance` for an offset, `thickness` for `side:
  "out"`, half of it for `centered`, none for `in`. A flange placed on a
  shelled horn's `end` sits on the wall's rim, whatever the thickness.
- `GET /geometry/{node}/surface` gives the surface the model holds, in
  the project's length unit: triangles in 3D, outline loops in 2D, with
  the node's issues. The GUI draws offsets and shells from it, and
  booleans holding them.

**CST** hollows a solid with *Shell Solid or Thicken Sheet*: a thickness,
walls inside, outside or centered, and picked faces left open, as here.
It builds the walls on its B-rep kernel and keeps outer corners sharp;
ours are the exact offset, round, and a case that can't be exact is
refused rather than built approximately.

## Sheets and wires

Conductors thinner than the cells: copper on a board, a wire antenna.
Resolving them would cost cells for nothing.

```json
{ "kind": "sheet", "name": "patch", "axis": "z", "at": "1.6", "material": 1,
  "profile": { "type": "box", "min": { "x": "0", "y": "0" }, "max": { "x": "30", "y": "40" } },
  "thickness": "0.035" }
{ "kind": "wire", "name": "dipole", "material": 1, "radius": "0.5",
  "path": [ { "x": "0", "y": "0", "z": "-75" }, { "x": "0", "y": "0", "z": "75" } ] }
```

- A **sheet** is its `profile` laid flat at `at` across `axis`, of no
  thickness on the grid. In 3D the profile is a plane shape that gives
  the two other axes (x and y across z); in 2D the axis is x or z and
  the profile a box along the other, a segment. The mesher puts a line
  through its plane. In an [extrude or a revolve](#extrude-and-revolve)
  or a [loft](#lofts) it is that node's profile instead, and takes no
  material.
- Its material is a conductor, PEC or a lossy metal; another is an
  `invalid_reference` issue. A sheet of PEC, or of lossy metal at least
  a skin depth thick at the top of the band, is **opaque**, a conductor's
  surface. A thinner one passes part of a wave as its **sheet
  conductance** σ·t says, so lossy metal wants its `thickness`; without
  one it is opaque.
- A **wire** runs from each point of its `path` to the next along x, then
  y, then z, on mesh lines, which the mesher puts through its points. Its
  `radius`, below the cell, sets its inductance (a thin-wire model), so a
  dipole resonates where its length and radius say, whatever the cell
  size. A radius above a cell's width over e is refused: make it a
  [tube](#tubes). Its points and radius must be constant; a lossy wire
  runs as PEC, with a warning (a straight one takes its loss).
- `POST /geometry/{node}/tube`, or *Make a tube* in the GUI, replaces a
  wire by an object with a tube of the same points, radius and material.
  The node keeps its id, name, place in the tree, transform and tags, so
  what refers to it still does. A wire along the axes gets its staircase
  corners as points, written from its points' coordinates.
- A wire with `"straight": true` runs straight from each point to the
  next, at any angle, and its points need not lie on mesh lines: a
  slanted wire, a loop or a helix drawn as a polygon keeps its length,
  where a wire along the axes is a staircase up to √2 longer. It is off
  by default, so a stored project keeps its meaning. Its points may be
  stretches (above), so a helix of four turns is one entry,
  `{ "x": "r * cos(8 * PI * $u)", "y": "r * sin(8 * PI * $u)", "z": "h * $u",
  "u": { "segments": 64 } }`; a wire along the axes takes none, as it
  would make a curve a staircase. A wire's points take no `through`,
  `fillet` or `chamfer`. Straight wires that
  share an end point join there; one ending on a conductor or an electric
  face is grounded. A port or element whose end lies on a straight wire
  joins it there, at the mesh lines the mesher puts through its ends; if
  both its ends lie on one wire, the wire leaves the stretch between them
  to it, so a port from `middle` feeds a straight dipole as it does one
  along the axes. Of lossy metal it takes its skin loss, the metal's
  surface impedance over its girth, where the skin depth is well under
  its radius. The 3D FDTD takes them on the CPU and the GPU. A straight
  wire joins a wire along the axes where one's end lies on the other, at
  a mesh node there; the two models differ a little per length, so keep
  a resonant stretch of one kind ([design](../design/fdtd-3d.md)).
- Ports and elements anchor on a wire: a discrete port from `middle`
  feeds a dipole, and the wire leaves its edge to it.
- Sheets and wires copy in copy nodes, and take transforms, but are no
  operands of a boolean. Wires are 3D only. Solvers list `sheets` and
  `wires` in their capabilities: the 2D FDTD takes sheets, the 3D FDTD
  both (on the GPU, sheets of lossy metal not).
- The GUI adds them from the tree's toolbar, edits a sheet's box profile
  and a wire's points, and draws them in both views.

## KiCad boards

A board laid out in KiCad comes in as a board node, from its
`.kicad_pcb` file (KiCad 6 or later), which the project keeps, so it
runs the same anywhere. The import opens it into nodes of its own, so
the geometry tree does for its layers, nets and parts what it does for
any node: disable, hide, tag, leave out of a setup.

```
POST /api/projects/{id}/geometry/boards
{ "name": "rf", "file_name": "rf.kicad_pcb", "content": "(kicad_pcb …)",
  "parameters": { "thickness": true, "copper": true, "dielectric": true,
                  "parts": true } }
```

```
rf               board { source: "6f1c…" }
├── F.Cu         board_layer { material: PEC, thickness: pcb_t_f_cu }   tag layer:F.Cu
│   ├── GND      board_net { net: "GND" }                               tag net:GND
│   └── RF       board_net { net: "/RF" }                               tag net:/RF
├── dielectric 1 board_layer { material: FR4, thickness: pcb_h_dielectric_1 }
├── B.Cu         board_layer { material: PEC }
│   └── GND      board_net { net: "GND" }
├── vias         board_vias
│   └── GND      board_net { net: "GND" }
└── parts        board_parts
    ├── C16      board_part                 element C16 on it
    └── U1       board_part
```

- The board sits as KiCad draws it seen from above: x as KiCad's, y
  KiCad's turned up (KiCad's points down), in millimeters, and z from 0
  at its bottom copper up through the stackup. Its transform moves it.
  3D projects only.
- Its **dielectric layers** are the outline (`Edge.Cuts`, arcs kept)
  extruded through each, less cutouts and holes without plating. Each
  takes its layer node's material; an import makes them from the
  stackup's εr and loss tangent (taken at 1 GHz, as KiCad gives no
  frequency), named by the stackup's material alone (`FR4`, `FR4 2` for
  another FR4 of other values), so the name stays true when its
  parameters change, and reuses a project material of that name and
  the same values. The import dialog shows the file's stackup as KiCad
  names it, with each layer's thickness, εr and tan δ. A board
  without a stackup is FR4 (εr 4.5) as thick as KiCad says.
- Its **copper** (tracks and arcs, filled zones, pads, vias' pads and
  drawn copper) is [sheets](#sheets-and-wires) of its layer node's
  material, PEC unless the import's `copper` names another conductor,
  each at its layer's height with the stackup's copper thickness. A net
  node holds one net's copper on its layer, named by the net with its
  path separators turned into `∕` (`/BTN_USR` is `BTN_USR`), copper of
  no net `no net`.
- Its **vias**, every plated hole a copper rod between its layers, of
  the copper of the layer it starts on, are a node of their own, by
  net, so they can be shown, hidden or left out apart from the copper
  they join.
- **Board parameters**: `parameters` picks which of the file's values
  become [parameters](parameters.md), so they can be changed, swept or
  optimized like any other; the GUI asks with a box for each. Absent,
  none do.
  - `thickness`: each dielectric layer's thickness, `pcb_h_<layer>`
    (`pcb_h_dielectric_1`);
  - `copper`: each copper layer's thickness, `pcb_t_<layer>`
    (`pcb_t_f_cu`);
  - `dielectric`: each new dielectric material's εr and tan δ,
    `pcb_er_<material>` and `pcb_tand_<material>` (`pcb_er_fr4`);
  - `parts`: each part's value, `pcb_<reference>` (`pcb_c1`), in the
    project's units of resistance, inductance or capacitance, which its
    element's value names, so a sweep or the optimizer can retune a
    matching network. A 0 Ω resistor gets none.

  A name taken already gets `_2` and on, so a second board's parameters
  are its own. A thickness goes in its layer node's `thickness`, in
  place of the file's; the GUI shows it in the stackup, and any
  expression may go there.
- **Disabling** a layer, net, the vias or a part takes it out of the
  model; hiding it in a view only hides it. The board's panel shows
  the stackup with a box per layer. A board's children come from its
  file: they cannot be made, deleted, moved or renamed, and take only
  `enabled`, `tags`, and on a layer `material` and `thickness`.
- **Pads anchor** points: `{ "anchor": { "node": "rf", "at": "J1.1" } }`
  is the center of pad 1 of J1 on its topmost copper, and `J1.1@B.Cu`
  the same point on another copper layer, so a port from a pad to the
  ground plane below runs from `J1.1` to `J1.1@B.Cu`.
- **Parts**: each footprint is a part node, named by its reference.
  Each two-pad resistor, inductor or capacitor becomes an element
  between its pads' centers, on its part node, named by its reference;
  the tree shows it there, and disabling the part takes it out. Its kind and value come from its
  simulation fields (`Sim.Device`, `Sim.Params`), else its value
  (`10pF`, `2.2nH`, `4k7`) and reference (R, L, C). A 0 Ω resistor
  becomes 1 mΩ; parts marked do-not-place are left out. The notes name
  each two-pad part left out and why, such as a value that doesn't read.
  Its element's `model` is its part number, from the footprint's first
  field of `MPN`, `Manufacturer Part Number`, `Manufacturer_Part_Number`
  or `PartNumber`, else its `Sim.Name`: with a [part
  model](elements.md#part-models) of that number, it runs as its maker
  measured it.
- **Diodes**: a footprint whose `Sim.Device` is `D`, or without one whose
  reference is `D` and a number, becomes a [diode](elements.md#diodes)
  from its anode's pad to its cathode's (`angle` 0). Its pads come from
  `Sim.Pins` (`1=K 2=A`, pad numbers), else pads named `A` and `K`, else
  pad 1 the cathode and pad 2 the anode; one with more pads and no
  `Sim.Pins` is left out, with a note. Its parameters come from its
  `Sim.Params` by SPICE's names (`is=4e-9 rs=13 cjo=0.14p`), in the
  project's units; names it doesn't model (`eg`, `xti`, …) are left
  out, with a note. A SPICE part model of its part number gives its
  parameters in their place. `Sim.Library` files are not read: load the
  `.model` as a part model, under the `Sim.Name`.
- **Parts of more pads**: a footprint of more than two pads, not a
  diode, whose part number has a [part model](elements.md#part-models)
  of two ports or more with `pads`, becomes a [multiport
  block](elements.md#multiport-blocks) on its part node, named by its
  reference: each port from its pad to the reference pad. A model
  without `pads`, or naming a pad the part lacks, places nothing, with
  a note; a part without a model gets nothing and no note, as
  connectors and ICs. Changing the model places its parts again.
- **Re-import**, `PUT …/geometry/{node}/board` with `file_name` and
  `content`, reads the new file and keeps its nodes by name: a layer,
  net or part still there keeps whether it is enabled, its tags, and a
  layer its material and thickness; new ones come enabled, gone ones go,
  with a note.
  Both answer with notes on what the file had and the board left out.
  - A board parameter that still holds a plain number takes the new
    file's value; one you made an expression of keeps it, with a note.
    A layer whose thickness you gave an expression of your own keeps it.
  - **A part keeps its element**, the one on its part node named by its
    reference: its topology, other values, whether it is enabled and its
    setups stay; its pads and value follow the file, the value as a
    board parameter does. Its part number stays unless the file gives
    another. A diode's parameters that hold plain numbers follow the
    file, one you made an expression keeps it, with a note; its bias and
    the rest you set stay. A multiport block's ports follow its pads,
    and its state stays. A part that changed kind gets a new element,
    with a note, and a gone part's element goes. An element deleted by
    hand comes back; to leave a part out, disable it, or mark it
    do-not-place in KiCad.
  - With `parameters`, the board has those kinds from now on: those
    asked for are added where missing, the others removed, the board
    then taking the file's values. A removed parameter that something
    else uses stays, with a note. The GUI asks, its boxes checked as the
    board has them now; without `parameters`, nothing is added or
    removed, and a new part gets a parameter when the board's others
    have them.
- A board node made with `createNode`, as undo makes it again, makes
  its children from its file as an import that asks for nothing.
- `GET …/geometry/{node}/board` gives the board as the GUI draws it:
  layers with their heights, nets, footprints with their pads' anchor
  names, and the copper and outline as loops.
- A board is no operand of a boolean. Its copper needs a solver with
  `sheets`.

## Drawn boards

A board without a file is drawn in the project: its `outline` is a plane
shape in x and y (a box or a polygon), and its children are yours to
make, rename, move and delete. It has the tree of an imported board,
and holds the copper you draw.

```json
{ "kind": "board", "name": "match", "outline": { "type": "box", "min": { "x": "0", "y": "0" }, "max": { "x": "L", "y": "20" } },
  "children": [
    { "kind": "board_layer", "name": "F.Cu", "material": 1, "copper": true, "children": [
      { "kind": "board_net", "name": "RF", "net": "RF", "children": [
        { "kind": "copper", "name": "feed", "shape": { "type": "path", "width": "microstrip_w(50, h, er)",
          "points": [{ "x": "0", "y": "10" }, { "x": "0", "y": "0" }] },
          "end": { "node": "match", "at": "C1.1" } } ] } ] },
    { "kind": "board_layer", "name": "core", "material": 2, "thickness": "h" },
    { "kind": "board_layer", "name": "B.Cu", "material": 1, "copper": true },
    { "kind": "board_vias", "name": "vias" },
    { "kind": "board_parts", "name": "parts", "children": [
      { "kind": "board_part", "name": "C1", "footprint": { "package": "0402", "layer": "F.Cu",
        "position": { "x": "12", "y": "10" }, "angle": "90", "pads": { "1": "RF", "2": "GND" } } } ] } ] }
```

- **Layers** come top down, as on an imported board, and are the one
  place heights come from. Bottom copper sits at z = 0, and copper takes
  no height: a dielectric's `thickness` is needed, and it is the outline
  extruded through it; a copper layer's (`copper: true`) is optional,
  for a sheet's conductance σ·t. Two copper layers with no dielectric
  between them are refused. The GUI's *Add a copper layer* adds `F.Cu`,
  then a dielectric and `B.Cu`, then `In1.Cu`, `In2.Cu`… each with a
  dielectric under it, just above the bottom copper.
- **Nets** go in a copper layer, or in the board's vias. Copper goes in a
  copper layer's net; a via goes in a net of the vias. A net is named by
  its `net`, which the GUI keeps equal to its node's name.
- **`copper`** is a `path`, `polygon`, `box` or `circle` in x and y: a
  sheet on its layer, of the layer's material and thickness. A path's
  first point may sit on anchor `start` and its last on `end`: a pad
  (`{ node: board, at: "C1.1" }`), another path's end
  (`{ node: "match/F.Cu/RF/feed", at: "end" }`) or a via (`center`).
  The point's own x and y then move it from there (`0`, `0` ends it on
  the anchor), and it follows when that moves. Anchors that come back to themselves are an error on the
  copper.
- **`zone`** is a copper fill in a copper layer's net: its `outline` (a
  plane shape, or the whole board when absent) less the copper of other
  nets on its layer grown by `clearance`, their corners round. A zone
  clears earlier zones of other nets on its layer, so the tree's order
  is their priority. `connect` says how it meets its own net:
  - `solid` (the default) fills up to its copper;
  - `thermal` keeps `thermal_gap` (the clearance when absent) around its
    net's pads and vias, crossed by four spokes `spoke_width` wide along
    the pad's axes; its traces join it solid;
  - `none` keeps its clearance from its own net too.

  `min_width` drops the parts narrower than it, as a board maker's fill
  does; absent, every part stays. A fill in pieces is one sheet each,
  named `pour 1`, `pour 2`…
- **`via`** is a plated hole of `drill` from copper layer `from` to
  `to`, with a round pad of `size` on each. Its `position` may sit on an
  anchor as copper's ends do.
- **`via_fence`** goes in a net of the vias and places vias of `drill`,
  `size`, `from` and `to` along copper path `along`: rows `offset` from
  its line, on both sides or one (`rows`: `both`, `left` or `right`,
  looking from its first point), every `pitch` or a little less so that
  they reach both ends. A via inside a bend, nearer the line than
  `offset`, is left out, as is one whose pad comes within `clearance`
  (none when absent) of another net's copper or via on the layers it
  crosses. It follows the line when the line changes. A fence that
  places no via is an issue on its node. A fence's vias reach the line's
  ends: a port on the domain's face needs the line to go on past the
  fence, as a short piece of its own.

```json
{ "kind": "zone", "name": "pour", "clearance": "0.3", "connect": "thermal", "spoke_width": "0.3" }
{ "kind": "via_fence", "name": "fence", "along": "match/F.Cu/RF/feed", "pitch": "1.5",
  "offset": "1.5", "drill": "0.3", "size": "0.6", "from": "F.Cu", "to": "B.Cu", "clearance": "0.2" }
```

- **Shorts and clearance**: copper of two nets on one copper layer that
  touches is a short, and copper closer than the board's `clearance`
  (0.2 mm when absent, KiCad's default) a gap under it. Each is a
  `clearance` [warning](model.md#warnings) on the first node of the pair, saying how far
  apart the two are and on which layer; warnings never block a run. Pads
  count with their part's net (a pad with none is *no net*, and a short
  of one says to give it its net), and a via's pad counts on every
  copper layer it crosses. A zone's fill and a fence's vias keep their
  own clearance, so only their shorts count. A KiCad board takes no
  `clearance`: KiCad checks its own. The layout view marks each where
  the two come closest, red for a short and amber for a gap, with the
  message on hover; the board's form sets the clearance.
- **Copper past the outline**: a trace, polygon, pad or via that reaches
  past the board's outline is a `past_outline` warning, saying how far.
  A made board is milled at its outline, so its copper ends there, but a
  run keeps what reaches past it. A trace's round end drawn to the edge
  reaches half its width past; end it flat there, or short of the edge.
  The layout view marks the farthest point amber.

- **Parts** take a built-in chip footprint, `0201`, `0402`, `0603`,
  `0805` or `1206` (two rectangular pads as KiCad's chip resistors have
  them, pad 1 at −x), or a footprint file the project keeps.
  `position` and `angle` (degrees) place it, `layer` is its copper
  layer, and `pads` names each pad's net. Its pads are anchors as an
  imported board's are, `C1.1` and `C1.1@B.Cu`. A drawn part gets no
  element by itself: its R, L, C or block goes from pad to pad, in the
  part. The part's form has *Add its element*, which makes one across
  its first two pads (an R, L or C by its reference's first letter, to
  change in the element's form), and links to it once there. In an
  anchor picker, choosing a part picks its board at its pad 1, and the
  *At* list gives every pad.
- **Footprint files**: `POST …/footprints { file_name, content }` reads
  a KiCad `.kicad_mod` and keeps it in the project's `footprints` under
  the name the file gives its footprint (`SOT-23`, a library prefix
  before `:` dropped), which a part's `package` then names. Reading a
  file of a name already kept replaces it, and every part of it changes;
  the chip sizes' names are taken. Only pads are read: `smd` pads are
  copper on their side, `thru_hole` pads copper on each layer they list
  (`*.Cu` all of them) with a plated barrel through the board, and pads
  sharing a number share its net; unplated holes, pads without a number,
  drawings and 3D models are left out, and the answer's `notes` say so.
  A file's `F.Cu` is the part's own layer and `B.Cu` the outer layer
  across the board; a part on the bottom is mirrored in x first, as
  KiCad flips it. `GET …/footprints` lists them with the parts using
  each, and `DELETE …/footprints/{name}` removes one no part uses. In
  the GUI, *Read a footprint file…* sits under a part's footprint
  choice, and the parts node lists the files.
- **Out to KiCad**: `GET …/geometry/{board}/kicad-footprint` gives a
  drawn board as `{ file_name, footprint, symbol_file_name, symbol,
  parts, notes }`, with the parameters' current values. The footprint,
  in KiCad 8's format, holds each net's copper on an outer layer as
  `smd` custom pads numbered by the net, one per piece, cut where a
  part's pad lies, with no mask opening; vias through the board are
  `thru_hole` pads of their net, and a keepout over the outline stops
  the board's own pours. The board's origin is the footprint's anchor,
  y down as KiCad's runs. Parts are footprints of their own: `parts`
  gives each one's footprint, value, side, place and turn in the same
  frame, and its pads' nets. The symbol has a pin per net, named and
  numbered as the pads, so the block goes in the schematic and takes its
  nets from its wires; it stays out of the BOM. Copper on an inner
  layer, or an issue on a node, is refused; vias not through the board
  are left out with a note. In the GUI, *Export to KiCad* on the board
  saves both files and shows the parts to place.
- **Anchors on copper** for ports, elements and outputs: a path's
  `start`, `end` and `corner 1`…, a via's `center`, `start` and `end`,
  and each of them dropped to another copper layer, as `start@B.Cu`. A
  discrete port goes from a line's end to the ground under it:
  `position: { anchor: { node: "match/F.Cu/RF/feed", at: "start" } }`,
  `end: { anchor: { …, at: "start@B.Cu" } }`.
- Disabling a layer, a net, copper, a zone, a via, a fence, the parts or
  a part leaves it out of the model, and out of what zones and fences
  keep clear of. What cannot be drawn, such as a part on a layer
  the board lacks, is an issue on its node, and the rest still builds.
- `GET …/geometry/{node}/board` gives a drawn board as it gives an
  imported one, with its `file_name` empty. Its copper and barrels name
  the `node` they come from, and its `drawn` part gives each copper
  path's line and width, the anchors of its copper and vias (`start`,
  `end`, `center`, dropped as `end@B.Cu`) and its issues by node.
- In the GUI, the geometry list's *Draw a board* adds a 20 × 10 board
  with copper on both sides of a 1.6 core. Each of its nodes has a form,
  with buttons for what it holds: layers, nets, traces, polygons, zones,
  vias, via fences and parts. A copper end anchored there gets its x and
  y set to 0.
- The 3D view's *Layout view* button shows a drawn board from above
  instead, to draw on. The current copper layer is drawn over the
  others, dimmed; hiding a layer in the tree hides it here. Its tools,
  each with a key:
  - **Select** (Esc): click copper to select it; drag a point of the
    selected trace, polygon or zone. Only points given as plain numbers
    move: a formula or an anchor is changed in the form. A trace's end
    dropped on a pad or another end, on its own layer, is anchored there.
  - **Trace** (T): click its points; click the last one again, or press
    Enter, to end it. Its width is a number or a formula
    (`microstrip_w(50, h, er)`).
  - **Polygon** (P) and **zone** (Z): click the corners and the last one
    again to close; *Fill the whole board* makes a zone without an
    outline.
  - **Via** (V), **via fence** (F, on the trace it follows) and **part**
    (C, of the package chosen). A part is named by its kind's letter, R
    for a resistor, C for a capacitor, L for an inductor or U for any
    other, and the next free number; *Add a part* in the tree asks the
    same.

  Points snap to the grid and, within 8 pixels, to pads, trace ends and
  vias on the current layer; snapping to one writes an anchor, so the
  trace follows it. A trace end that touches nothing is marked red, one
  on copper of its net without an anchor amber; ends on the board's
  edge, where a port goes, are left alone. While a trace is drawn or
  selected, the largest clearance of another net's zone on its layer is
  drawn around it. New copper goes in the net chosen beside the layer,
  where **+** adds a net to the layer by name; vias and fences go in the
  board's vias, in the net of that name. Elements and discrete ports and
  sources are drawn over the board as their paths seen from above, named,
  elements amber and the rest magenta; one along z shows as a dot.
  Disabled copper and vias are drawn faint, and in the tree a disabled
  node's name is struck through.

## Triangle meshes

A solid from another tool comes in as a mesh node, from an STL file
(ASCII or binary), whose triangles the project keeps:

```
POST /api/projects/{id}/geometry/meshes
{ "name": "horn", "file_name": "horn.stl", "base64": "…", "scale": "25.4" }
```

```json
{ "kind": "mesh", "name": "horn", "source": "9a40…", "material": 2,
  "scale": "25.4" }
```

- ASCII STL may come as `text` instead of `base64`. Vertices are shared
  where equal; triangles of no area are left out, with a note.
- STL has no units: `scale` is the project's length units per unit of
  the file, 1 when absent (25.4 for a file in inches in a project in
  millimeters). Its transform then places it. 3D projects only.
- It fills its `material` (PEC unless given) where its triangles bound:
  each edge must join two triangles, turned opposite ways. A mesh with
  holes imports, with notes, but fills nothing and is an issue on the
  node until a closed file replaces it.
- It may be an operand of a [boolean](#booleans): a box less a mesh, or
  a mesh cut by a plane's box. The GUI draws a mesh in a boolean
  see-through, as itself.
- **Re-import**, `PUT …/geometry/{node}/mesh` with `file_name` and
  `text` or `base64`, keeps its material, scale and transform.
  `GET …/geometry/{node}/mesh` gives its triangles in the file's
  numbers.
- It needs a solver with `meshes`; the 3D FDTD has them.

## Copies

A copy node holds nodes as a group does, and copies them: its contents
are the first copy, and the node makes the rest. An edit to the
contents edits every copy.

```json
{ "kind": "symmetric", "name": "cell", "group": "C4v", "axis": "z",
  "origin": { "x": "0", "y": "0", "z": "0" },
  "children": [ { "kind": "object", "name": "arm", "material": 2,
                  "shape": { "type": "box", "min": { … }, "max": { … } } } ] }
```

- An **array** steps its contents on a lattice: one to three directions
  (as many as the project has axes), each a `count` and a `step`. Copy
  (i, j, k) moves by i steps of the first, j of the second and k of the
  third. Steps are vectors and need not lie along the axes, so
  triangular and oblique lattices come out as well:
  `"steps": [{ "count": "8", "step": { "x": "10" } }, { "count": "4",
  "step": { "x": "5", "y": "8.66" } }]`.
- A **mirror** gives its contents and their image across the plane
  through `origin` normal to `axis`.
- A **polar** node turns its contents `count` times by 360°/count about
  `axis` through `origin`, as a rotation turns: Cₙ.
- A **symmetric** node makes a point group of its contents about `axis`
  through `origin`: `C2` … `C8` turn as polar nodes do; `C2v` … `C8v`
  also mirror across n planes holding the axis, the first holding the
  axis' first other axis (x about z or y, y about x); `Cs` is that one
  mirror plane alone. Its contents are one part of the whole, such as
  an eighth of a C₄ᵥ metasurface cell.
- Axes and origins: polar and symmetric nodes turn about y (`axis` left
  out, or `"y"`) in 2D, in the x–z plane, and take any axis in 3D. A
  mirror is across x or z in 2D, any axis in 3D. 1D projects take
  arrays and mirrors, along and across z. An `origin` or a `step` may
  leave out axes, which are 0; `origin` absent is the coordinate origin.
- Counts are constant, whole and at least 1 (`out_of_range` otherwise),
  and a node makes at most 10 000 copies.
- A copy node's transform moves all its copies, as a group's does; the
  copies are made in its frame.
- Copy nodes nest: an array of symmetric cells copies every part of
  every cell.

In the model, each object or boolean in a copy node is **one union of
its copies**, so copies that touch, as a part does its mirror image at
a plane, join without a seam. Every solver takes such unions, even one
without booleans: they are its shapes side by side. The model's
`copies` lists each copy node with its copies as maps of space, the
identity first, for solvers that reduce a run by a symmetry or a
lattice.

**Copies may differ.** Fields inside a copy node may use its copy
indices: `$i`, `$j` and `$k` of the nearest array (its place along each
step), `$n` of the nearest mirror, polar or symmetric node (its number),
all from 0 ([expressions](expressions.md#copy-indices)). A row of bars
each wider than the last:

```json
{ "kind": "array", "name": "row",
  "steps": [{ "count": "8", "step": { "x": "10" } }],
  "children": [ { "kind": "object", "name": "bar", "material": 2,
                  "shape": { "type": "box", "min": { "x": "0", "z": "0" },
                             "max": { "x": "1 + 0.5 * $i", "z": "1" } } } ] }
```

A copy node whose contents use its indices is a pattern, not a symmetry:
the model's `copies` marks it `"pattern": true`, so a solver does not
reduce a run by it. `GET /geometry/copies` gives each node whose own
fields use the indices with its fields for every copy, as the GUI draws
them.

### Masks and cell states

An array may give each copy a **state**: `"cells"` names a
[mask](parameters.md#masks) whose size is the array's counts, or gives
`states`, an expression in `$i`, `$j` and `$k`, such as a
checkerboard `"2 * fract(($i + $j) / 2)"`:

```json
{ "kind": "array", "name": "patch",
  "steps": [{ "count": "8", "step": { "x": "1" } },
            { "count": "8", "step": { "z": "1" } }],
  "cells": { "mask": "pixels", "corners": { "kind": "join", "width": "0.1" } },
  "children": [ { "kind": "object", "name": "pixel", "material": 1,
                  "shape": { "type": "box", "min": { "x": "0", "z": "0" },
                             "max": { "x": "1", "z": "1" } } } ] }
```

- A copy in state 0 is left out, with its elements and outputs;
  `"absent": false` keeps it, for coding metasurfaces whose every cell
  is there.
- `$m` is a copy's state in its contents' fields, as `$i` is its
  place: a load `"C0 + $m * dC"`, a patch turned `"90 * $m"`.
- A mask's size other than the counts, or a state below 0, is an issue
  on the array; states are rounded to whole numbers.
- `corners` handles cells that meet only at a corner, a contact of no
  width whose current depends on the mesh. `join` adds a square of
  metal `width` across at each such corner (an edge in 3D), so diagonal
  neighbors connect; `separate` cuts one out, so they never touch.
  Without it they stay as drawn. Sheets take `join` only.
- The mesh does not move when a cell flips: a masked array is meshed
  as if every copy were there, in its top state, so the cost of a
  search changes by the cells alone. The model lists those lines in
  `mask_planes`, and the FDTD solvers mesh through them. With
  `corners`, they also hold the faces of a corner's square at every
  face inside the lattice, since any of them may hold one.
- In the GUI, an array's **Cells** shows its mask: click a cell to step
  its state, or use Random, Clear, Fill, Invert and the value as text,
  as the **Masks** tab does. A state expression shows the states it
  gives, as a grid.
- `GET /geometry/cells` gives each array's copy states, as the GUI
  uses them: the views draw left-out copies as dashed outlines (faint
  edges in 3D).

**Elements** whose `parent` is a copy node, or in one, copy with it.
Each copy is named by its place: `load[3]` in a polar node, `load[2,1]`
in a two-direction array, `load[1][5]` for a symmetric cell in a row,
the outer node's index first. The model gives each the indices in
`copy`, and the values of `$i`, `$j`, `$k` and `$n` it was evaluated for
in `indices`; its values may use them, as a graded load does.

**Outputs** in a copy node copy with it in the same way, `probe[2]`:
probes, voltages, currents, and monitors and far-field boxes with a
region; each copy has results of its own, with its number in `copy`
([results](../results.md)). Outputs placed nowhere, such as S-parameters,
stay one.

**Excitations** copy only when the node says so, `"excitations":
"copy"`, since a feed usually breaks the symmetry on purpose; otherwise
they stay in the first copy. Copied, each copy of a port, source or
current density is an excitation of its own in the model (a plane wave,
placed nowhere, stays one), named
`feed[2]`, with `copy`, its number, numbered over the nodes that copy
excitations, the outermost first and an array's last index fastest. Its
terminals carry the number too, `{ "excitation": 0, "copy": 5, "mode":
0 }`, so an S-matrix has a row and a column per copy: an array of 64
ports is one port in the project. A mirror across a waveguide port's
face takes it to the opposite face; a turn that moves the face's axis,
or a box off the axes, is `unplaceable`. Polarization angles stay as
they are, as under a parent's transform. Drives grade by copy
([setups](setups.md#solving-excitations-together)).

In the GUI, select nodes and pick *Repeat the selection* to put them in a new copy
node; the views draw every copy. An array's **Cells** picks a mask or a
state expression, whether state 0 is left out, and the diagonal corners.

## Anchors

Elements, excitations and outputs may sit on the geometry, so that a
feed moves with its antenna and a load stays in its gap when the sizes
change. Two fields do it, and the model resolves both at update, so the
solvers see plain points.

**An anchor** on any point (a position, an end, a region's corner):

```json
{ "anchor": { "node": "cell/arm", "at": "x_max" }, "z": "0.5" }
```

- `node` is a node's id or path, stored as its id. `at` names a feature
  of the node, its own or its bounds' (below); without it the point is
  at the node's origin.
- The coordinates are offsets from the feature in its **frame**: z out
  of a face, x and y across it (below). Absent ones are 0. The point
  moves, turns and scales with the node.
- Nodes themselves may sit on anchors: see [Placing nodes](#placing-nodes).

The features, in the shape's own coordinates:

| Shape | Features |
|---|---|
| Box (interval, rectangle, cuboid) | `center`; face centers `x_min` … `z_max`; edge middles and corners as their faces joined by `·`: `x_max·z_max`, `x_min·y_min·z_min` |
| Polygon | `center` (of its bounds), `corner k`, `side k` from corner k to k + 1 (on an arc, its middle; only straight sides are flat faces); a hole's as `hole h·corner k`, `hole h·side k`; see stretches below |
| Path | `center` (of its bounds), `start`, `end`, `corner k` (its points) |
| Circle, ellipse, ring, sphere, ellipsoid | `center` |
| Cylinder, cone | `center`, `start`, `end` (its axis' ends) |
| Torus | `center` |
| Revolve node | `center` (of its bounds), `origin` |
| Loft node | `center` (of its bounds); `start` and `end`, its first and last profile's centers (the last turned by the twist), their normals out along the axis |
| Wire node | `start`, `end`, `middle` (half its length along its runs, or its pieces when straight), `points[k]`; a stretch's last point `points[k] end` |
| Board node | each pad as `J1.1` (reference and number), at its topmost copper; `J1.1@In1.Cu` on another copper layer |
| Extrude node | `center`; its cap centers `start` and `end`; for a polygon or box profile also `side k`, `corner k` (at mid height), `start·side k`, `end·corner k`, …, moved in with the taper |

**Bounds.** Every node, a group, a boolean, a copy node, a mesh or a
board as well as an object, also has the box's names over its bounds,
in its own frame: `center`, `x_min` … `z_max`, `x_max·z_min` and the
rest. Its own names come first: a box's bounds are the box, and a
circle's `x_max` is its rightmost point. A group's bounds hold its
enabled contents with their transforms (not a top-level node, below),
a copy node's every copy; a boolean's are its operands' for `union`, its
first operand's for `subtract`, and the overlap of its operands' for
`intersect`. They are a box around the result, not always touching it.
Info carries each node's `bounds`.

**Frames.** Every feature has a frame: its point, a normal **w** and
**u** and **v** across it, right-handed, in the node's own coordinates.

| Feature | w |
|---|---|
| A flat face: a box's `x_max`, a polygon's `side k`, an extrude's cap or side | out of the face |
| A box's edge or corner (`x_max·z_max`), an extrude's `corner k` or `start·side k` | the sum of its faces' normals, normalized |
| A polygon's `corner k` | out along the bisector of its two sides |
| `start` and `end` of a path, a wire, a cylinder or a cone | along the line, out of it: back at `start`, on at `end` |
| A wire's `middle`, `points[k]` | along the wire |
| `center`, the origin, pads, a path's corners | the node's z |

- **u** is the node's x across w, or its y when w lies along x; **v** is
  w × u. On a box's `z_max` the frame is the node's own axes; on `x_max`
  it is (y, z, x).
- **In 2D**, w lies in the x–z plane and u is x turned as z is turned
  into w.
- Holes' sides point into the hole, out of the solid.

Corners and sides count the list's entries, not a stretch's samples: a
stretch's `corner k` is its first point and `corner k end` its last, and
`side k` runs from an entry's last point to the next entry. The points
inside a stretch are no features, so a change of `segments` moves no
anchor. The same holds for an extrude's `side k` and `corner k`.

A corner with a `fillet` or `chamfer`, of a polygon or a box, keeps its
point as written: the sharp corner the bevel cuts away, off the metal by
the bevel. Put a load on the bevel itself with offsets from it, or at a
`side`.

The order of the parts of a name does not matter: `z_max·x_min` is
`x_min·z_max`. `GET …/geometry/{node_id}/anchors` lists a node's origin
and features where they are now, with each one's `normal` and `u`, and
which are flat faces.

**A parent** puts a whole element, excitation or output in a node:
`"parent": "cell"`. Its points are then in the node's frame, so it
moves and turns with it; it is left out when the node is disabled or a
setup leaves it out, and it is deleted with the node's contents. An
anchored point uses its anchor's frame instead.

**Enabled.** `"enabled": false` leaves an element, excitation or output
out of the model on its own, as it does a node, keeping its settings;
it is stored only while false.

**A gap**, `"gap": true`, spans an element, a discrete port, a source or a voltage
output across the gap between two faces. Both ends anchor at flat faces
(box faces, polygon sides, extrusion sides and caps) and give no
offsets; the ends then sit in the middle of where the faces overlap,
one on each face, so the load follows as the geometry changes. The
faces must be parallel, apart and overlapping, in 2D or 3D.

**Turns.** A point may sit in a node turned by any angle. What must lie
along the axes, a port's rectangle, a monitor's or a current's region,
or a 2D edge, must stay there: turns by multiples of 90° and mirrors
keep it (a region's corners swap as needed), other angles raise an
`unplaceable` issue at update. A point whose node or anchor cannot be
resolved, such as a transform without a constant value, raises the
same issue.

**Deleting.** Deleting a node with loads in it needs `with_contents`,
and is refused while a load outside it anchors to it. Replacing the
whole geometry is refused while any load has a parent or an anchor, as
the new nodes get new ids.

## Placing nodes

A node may sit on an anchor, so that a patch stays on its substrate and
a connector on its board's edge when sizes change:

```json
{ "kind": "object", "name": "patch", "material": 1,
  "shape": { "type": "box", "min": { "x": "-w/2", "y": "-l/2", "z": "0" },
                            "max": { "x": "w/2",  "y": "l/2",  "z": "t" } },
  "place": { "on": { "node": "substrate", "at": "z_max" }, "by": "z_min" } }
```

- **`on`** is an anchor, as a point's: a node and its feature, or the
  node's origin without `at`.
- **`by`** names a feature of the node itself, its own shape's or its
  bounds'. The node turns so that this feature's frame faces the
  target's: the same point, opposite w, the same u. A box placed
  `by: "z_min"` on `z_max` sits on top; `by: "x_min"` on the same face
  stands it on its side. In 2D the turn is about v, so nothing mirrors.
- **Without `by`**, the anchor is a **work plane**: the node's x, y and
  z run along its u, v and w. On a top face that is a plain move.
- **The transform works in the anchor's frame**, after placing:
  `translate` moves along u, v and w (written x, y and z), and `rotate`
  turns about them: `"rotate": "45", "axis": "z"` spins the node on the
  face. A recess is a work plane and a negative z.
- **The placement is worked out where the node is**, so it lands on its
  anchor whatever groups it is in; copy nodes then copy it with the rest.
  A placement uses copy 0's values: where the node's transform or its
  target's fields use a copy index, every copy sits where copy 0 does,
  with a warning.
- The target frame turns but neither scales nor mirrors, so a node keeps
  its sizes on a scaled target. A shape that must lie across the axes,
  as a sheet, raises `unplaceable` when a placement turns it off them.
- `PATCH` with `"place": null` clears it.

**Refused** (400): placing a node on itself, on a node in it or on one
it is in, a `by` it doesn't have, and a chain of placements that comes
back to where it started, through anchors or through bounds (a group
placed on a node that is placed on the group's contents). The message
names the chain. A target's feature that goes away later, such as
`side 7` of a polygon that now has five sides, raises `unplaceable` at
update. Deleting a node that something is placed on is refused (409,
`in_use`), as for loads.

**Top level.** `"top_level": true` makes the node's own transform, or
its placement, global: no transform of the nodes it is in applies. It
stays in its group for the rest: its order among its siblings, being
switched off with the group, tags, and as an operand of a boolean, where
it is combined where it is. Copy nodes don't copy it: it is left once,
as outside them, and a copy index in its fields is an error. It is
stored only while true.

Info carries a placed or top-level node's `placed_map`, its map to its
parent's frame (to the project's, top level) in project units, so
clients draw it without working placements out; it is absent while the
node cannot be placed. The model gives each object one composed map as
before: solvers see no placements.

## Routes

| Route | |
|---|---|
| `GET /api/projects/{id}/geometry` | Every node, in id order, with its path, parent and index |
| `GET …/geometry/tree` | The top's nodes in order, each with its `children` nested |
| `POST …/geometry` | Creates a node, and the nodes in its `children` inside it |
| `PUT …/geometry` | Replaces the whole tree from a list of nodes with their children |
| `GET`, `PATCH`, `DELETE …/geometry/{node_id}` | One node; `DELETE ?with_contents=true` takes what it holds along |
| `POST …/geometry/edits` | A batch of edits, all or none, or a dry run |
| `GET …/geometry/at?x=…&y=…&z=…` | What fills a point |
| `GET …/geometry/{node_id}/anchors` | A node's origin and shape features where they are now |

`PATCH` changes the given fields; a node keeps its kind. `"parent": null`
moves a node to the top, `"material": null` clears a material.

## Edits at once

`POST /api/projects/{id}/geometry/edits` applies `create`, `update` and
`delete` edits in order, as one revision: if any is refused, none
applies, and the error names the edit. A later edit may name what an
earlier one created by its path.

```json
{ "edits": [
    { "op": "create", "node": { "kind": "group", "name": "cell" } },
    { "op": "create", "node": { "kind": "object", "name": "patch", "material": 2,
                                "parent": "cell", "shape": { … } } },
    { "op": "update", "node": "cell/patch", "patch": { "name": "arm" } },
    { "op": "delete", "node": 7, "with_contents": true } ],
  "dry_run": true }
```

The answer lists the node each edit acted on. With `"dry_run": true`
nothing changes, and the answer also gives the `issues` and `warnings`
the resulting model would have: the cheapest check that a change does
what was meant.

`GET /api/projects/{id}/geometry/at?x=10&z=30` names what fills a point as
the solvers see it: the object or boolean in front there, its path and
its material, or the domain's background. It reads the project as it is,
not the last updated model.

## Replacing the geometry

`PUT /api/projects/{id}/geometry` replaces the whole tree in one edit,
giving every node a new id; setups forget the nodes they left out.
`PATCH` on one node changes only the given fields and keeps its id.
