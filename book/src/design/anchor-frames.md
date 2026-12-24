# Anchors as frames

*Proposal, accepted and built 2026-12-24*; the [geometry](../project/geometry.md#placing-nodes)
page documents it as built. Where the build differs: cycles are refused
with 400 `invalid_request` naming the chain, as every refused edit is;
graded copies are placed with copy 0's values, with a warning; in 2D a
mated node turns about v. Item 2 of the [geometry review](geometry-review.md):
every anchor gives a frame, any node may be placed on one, every node has
anchors on its bounds, and any node may leave its parents' transforms.

## The pain

- **Parts on parts.** A patch sits on a substrate, a connector on a board
  edge, a horn on a waveguide flange. Each is written today as a
  translate that repeats the other part's sizes: `"z": "h_sub"`. When a
  size changes, the expressions must follow by hand, and an optimizer
  that moves one part leaves the next one floating.
- **Tilted faces.** A feed on a turned panel, or a sensor on a cone,
  needs the face's normal. The only way now is to work the rotation
  out by hand, from one angle about one axis.
- **Groups have no handles.** Anchors name features of shapes, so a
  group, a boolean, a mesh or a board has only its origin. "Put the
  radome's bottom on the array's top" can't be said.
- **Groups move everything in them.** A node kept in a group for its
  order, tags and switching on and off must also take the group's
  placement. Godot has `top_level` for exactly this.

Loads already anchor to features ([geometry](../project/geometry.md#anchors)).
Those anchors are points; this proposal gives them a direction too and
lets geometry use them.

**How others do it.**
- **CST**: a *working coordinate system* (WCS) is an origin with w and u
  axes. Shapes are drawn in it, and *align* operations snap it onto a
  face, an edge or a point. A stored WCS is an *anchor point*. The WCS
  is a mode of the editor, not part of the data: a shape made in it is
  stored by the WCS's values at the time, and doesn't follow the face
  later.
- **Onshape mate connectors**: an origin, a z axis and an x axis on a
  face, an edge or a vertex. A mate brings two connectors together,
  with *flip* and a 90° turn as options.
- **BOSL2** (OpenSCAD): `attach(TOP, BOTTOM)` turns a child so that its
  bottom anchor faces the parent's top anchor. `position(TOP)` only
  moves it. Every shape has the same named anchors on its bounds, and
  edges and corners point along the sum of their faces' directions.
- **HFSS**: a *face coordinate system* has its origin on a face and its
  x axis toward another point of it, and it follows the face.
- **Godot**: `top_level` keeps a node in the tree but makes its
  transform global.

We take the frames from Onshape and BOSL2 (data, not an editor mode, so
a part follows its face), the shared bounds vocabulary from BOSL2, and
`top_level` from Godot. Mating is one operation, without a separate
"move only" form: without `by`, the anchor is a work plane, as in CST.

## Frames

Every anchor, whether a feature or a node's origin, has a **frame**: an
origin, a normal **w**, and **u** and **v** across it, right-handed, in
the node's own coordinates before its transforms.

| Feature | w |
|---|---|
| A flat face: a box's `x_max`, a polygon's `side k`, an extrude's cap or side | out of the face |
| A box's edge or corner (`x_max·z_max`) | the sum of its faces' normals, normalized |
| A polygon's `corner k` | out along the bisector of its two sides |
| `start` and `end` of a path, a wire, a cylinder or a cone | along the line, out of it: back at `start`, on at `end` |
| A wire's `middle`, `points[k]` | along the wire |
| `center`, `origin`, anything else | the node's z |

- **u** is the node's x projected onto the plane across w, or its y when
  w lies along x. **v** is w × u. On a box's `z_max` the frame is the
  node's own axes; on `x_max` it is (y, z, x).
- **In 2D**, w lies in the x–z plane and u is x turned as z is turned
  into w. The frame has no spin to choose.
- **In 1D**, w is +z or −z.
- `GET …/geometry/{node}/anchors` gives each feature's w and u with its
  point.

**Points take the frame.** An anchored point's offsets become offsets in
its feature's frame, written x, y and z for u, v and w:
`{ "anchor": { "node": "patch", "at": "x_max" }, "z": "1" }` is 1 mm out
of the face, wherever the patch turns. Today they are in the node's
frame. On `center`, `origin` and the z faces the two agree.

## Bounds anchors on every node

Every node gets the box vocabulary over its **bounds**, in its own frame:
`center`, `x_min` … `z_max`, edges such as `x_max·z_min`, and corners.
Groups, booleans, copy nodes, meshes, boards, extrudes and revolves can
then be placed and anchored.

- A shape's own names come first. A box's bounds are the box, so its
  names already mean the same; a circle's `x_max` is the middle of its
  bounds' face, which is the circle's rightmost point.
- **A group**'s bounds hold its enabled contents with their transforms.
  **A copy node**'s bounds hold every copy. **A boolean**'s bounds are
  those of the union of its operands, of the first operand for
  `subtract`, and of the overlap of the operands' bounds for
  `intersect`. They are a box around the result, not always touching
  it.
- Bounds frames are box frames, so their normals lie along the node's
  axes.

## Placing a node

```json
{ "kind": "object", "name": "patch", "material": 2,
  "shape": { "type": "box", "min": { "x": "-w/2", "y": "-l/2", "z": "0" },
                            "max": { "x": "w/2",  "y": "l/2",  "z": "t" } },
  "place": { "on": { "node": "substrate", "at": "z_max" }, "by": "z_min" } }
```

`place` puts a node on an anchor:

- **`on`** is an anchor, as a point's is: a node and a feature, or the
  node's origin without `at`.
- **`by`** names a feature of the node itself, its own shape's or its
  bounds'. The node is turned so that this feature's frame faces the
  target's: same point, opposite w, same u. A box placed `by: "z_min"`
  on `z_max` sits on top. Placed `by: "x_min"` on the same face, it
  stands on its side.
- **Without `by`**, the anchor is a **work plane**: the node's own axes
  become the frame's, x along u, z along w. The node is drawn on the
  face as though the face were the xy plane, which is how CST draws in
  a WCS. On a top face that is a plain move.
- **The node's transform works in the anchor's frame**, after placing:
  `translate` offsets along u, v and w (written x, y, z), and `rotate`
  turns about them. `"rotate": "45", "axis": "z"` spins the node on the
  face. Placing therefore takes no offset or spin of its own.
- **The placement is worked out in the parent's frame**, so the node
  lands on the anchor whatever groups it is in. Groups and copy nodes
  above it then apply as usual: a placed node inside an array lands on
  its anchor in copy 0 and is copied with the rest.
- **Copies may differ**: where the target or the node itself is graded
  by `$i`, each copy is placed on its own copy's anchor, as the model
  evaluates copies at update.
- Shapes that must lie across an axis, today's sheets and boxes in 2D
  edges, keep their rule: a placement that turns them off the axes
  raises `unplaceable`, as loads do.

**Refused** with 400 `placement_cycle`, naming the chain:
- a node placed on itself, its own contents or a node it is in;
- a chain of placements that comes back to where it started, through
  anchors or through bounds (a group placed on a node that is placed on
  the group's contents).

**At update**, a feature that no longer exists, such as `side 7` of a
polygon that now has five sides, raises `unplaceable` on the node.
Deleting a node that something is placed on is refused (409, `in_use`),
as for loads.

**The model and the solvers** are unchanged. A placement is part of the
one composed map each object gets, which may now turn about any axis.
The 3D solvers already test points through any map.

## Leaving the parents' transforms

```json
{ "kind": "object", "name": "probe", "top_level": true, "parent": "antenna", … }
```

`"top_level": true` makes the node's own transform, or its placement,
global: no ancestor's transform applies to it. It stays in the tree for
everything else: its order among its siblings, being switched off with
its group, tags, and as an operand of a boolean.

- **In a boolean**, it is combined where it is, in the project's frame;
  the boolean's own transform doesn't move it.
- **In a copy node**, it isn't copied: copies are made in the copy
  node's frame, which it has left. `$i` in its fields is then an error,
  as outside any copy node.
- Loads placed in it (`parent`) follow it as they follow any node.
- It is stored only while true.

## In the GUI

- **Inspector**: a node's inspector gets a *Place* row: a target node, its
  feature from the anchors list, and the node's own feature, or *work
  plane*. It also gets a *top level* switch.
- **While editing**: the view draws the target frame's u, v and w while
  a placement is being edited, and a small mark on each placed node.
- **Tree**: placed and top-level nodes show an icon there.

## Phases

1. **Frames**: w and u on every feature, points' offsets in their
   frames, bounds anchors on every node, and the anchors list with
   frames.
2. **Placing**: `place` with `on` and `by`, transforms in the frame,
   cycles, graded copies, and the GUI row.
3. **Top level**: `top_level`, in the model and the GUI.

## Decided

- **Points' offsets are in their feature's frame**, so points and nodes
  use one frame. Saved projects with offsets on faces other than the z
  faces are listed when it is built and rewritten once, by a script.
- **Mating only, no flip.** A node flush inside a face is placed as a
  work plane and moved by its transform's z, as a recess is drawn with a
  negative z.
- **A top-level node in a copy node is not copied.**

## Not proposed

- **A WCS as an editor mode**, as in CST: a shape made in it doesn't
  follow the face. A group placed on an anchor does the same job and
  follows.
- **Rotations about any axis in `transform`**: frames give any
  orientation, from a face.
- **Expressions that read anchors** (`bounds("board").z_max`): item 10
  of the review.
