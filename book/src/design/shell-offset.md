# Shell and offset

*Proposal, accepted and built 2026-12-24*; the [geometry](../project/geometry.md#offset-and-shell)
page documents it as built. Where the build differs: open faces that
don't fit the child are an `invalid_shape` issue on the node, found
when the model is made, not a 400 on the edit; the bevels' route
became `GET /geometry/{node}/surface`, which serves offsets, shells and
booleans holding them too; a 2D surface comes as outline loops; and a
wall through the whole child has a warning code of its own,
`thick_wall`. Items 1 and 5 of the [geometry review](geometry-review.md):
every solid gets a distance, which gives two operation nodes, `offset`
and `shell`, exact or refused.

## The pain

- **Walls as two solids.** A horn, a waveguide or a radome is drawn
  today as an outer solid minus an inner one. Both repeat the sizes,
  one of them grown by the wall: `"a/2 + t"` beside `"a/2"`. The inner
  one must be stretched past the open ends by hand. A flared horn needs
  a second flare worked out so that the wall stays even.
- **Tubes are a field of cylinders and cones.** `inner_radius` and
  `inner_end_radius` make a tube, but only of those two shapes. A
  hollow sphere, box or revolved horn is a boolean again.
- **No etch bias.** Over-etching or a plating layer moves every edge of
  a pattern by the same distance. An optimizer that should check how a
  filter survives ±20 µm of etch has no way to say it.
- **Rough edges near metal.** The 3D solver samples point tests to find
  how much of each cell edge and face is open. A distance would give it
  the surface's position and normal directly. That is a later use, not
  part of this proposal, but the same distance serves it.

**How others do it.**
- **CST**: *Shell Solid or Thicken Sheet* hollows a solid by
  subtracting "a smaller but equally shaped solid", with the walls
  *inside*, *outside* or *centered*, and a thickness. Faces picked
  first are left open: picking a waveguide's two ends makes a tube. It
  works on the kernel's B-rep, and fails when the offset surfaces
  can't be built.
- **HFSS, Onshape, Fusion**: *thicken* and *shell* as B-rep operations,
  with the same three sides and open faces. Outer edges extend their
  faces until they meet, so a box's outer wall stays sharp.
- **OpenSCAD**: `offset(r)` in 2D rounds corners, `offset(delta)` keeps
  them sharp; 3D has only `minkowski()`, slow on meshes.
- **SDF tools** (libfive, Blender's volume nodes): an offset is the
  distance minus d, a shell is `|d| - t/2`. Both are approximate once
  the distance is only a bound, as through booleans.

We take CST's form (a thickness, a side, open faces) and the SDF
definition, kept to where our distance is exact. Where it isn't, the
model refuses with an issue, rather than an approximate result or a
kernel failure.

## Distances

Every solid gets a **signed distance**: how far a point is from its
surface, negative inside. It is internal: the model and the API don't
change, and the solvers keep their point tests.

- **Exact** for boxes without bevels, spheres, ellipsoids (by Newton's
  method to the last digits), cylinders, cones, tori, extrusions
  (tapered ones too: their faces are planes and, where corners round,
  cones), revolves, closed meshes, and in 2D every profile: polygons
  with arcs and holes, circles, ellipses, rings, paths.
- **Through booleans** a distance is exact on one side only: outside a
  union (the nearest operand), inside an intersection (the nearest
  wall). A subtract is an intersection with the complement of the rest.
  A group counts as the union of its contents, a copy node as the union
  of its copies.
- **Not yet exact**: shapes with bevels (box bevels, boolean bevels).
  An offset or a shell of one is refused with an issue, until their
  distances are built.

## Offset

```
offset { material, distance }      one child: a solid, a group, a boolean or a shape node
```

An **offset** grows its child by `distance`, or shrinks it when the
distance is negative: it holds the points within `distance` of the child
outside, or at least −`distance` inside it.

- **Growing rounds** convex edges and corners with radius `distance`,
  as an etch or a plating does. A box grown by 1 has edges that are
  quarter cylinders of radius 1. **Shrinking** keeps convex edges sharp
  and rounds concave ones.
- **Exact cases.** Growing works through unions; shrinking works
  through intersections and subtracts (the first operand shrinks, the
  rest grow). An offset of an offset adds up while the signs agree.
  Anything else, such as growing an intersection, is refused with an
  `unsupported` issue naming the node: the result would not be the
  offset.
- **In 2D** it offsets the profile; **in 1D** it moves both ends of an
  interval.
- The node holds the **material**, as a boolean does. Its child takes
  none of its own. Inside a boolean it is an operand without one.
- A shrink that leaves nothing gives a warning and no object.
- `distance` is a length expression, so it may be a parameter, swept or
  optimized: `"distance": "etch"`.

## Shell

```
shell { material, thickness, side, open? }      one child, as for offset
```

A **shell** keeps a wall of `thickness` along its child's surface:

| `side` | Wall | Same as |
|---|---|---|
| `in` | inside the surface; the outside sizes stay | child − offset(child, −t) |
| `out` | outside the surface; the inside sizes stay | offset(child, t) − child |
| `centered` | half each way | offset(child, t/2) − offset(child, −t/2) |

- A waveguide is its air drawn as a box, shelled `out` with
  `open: ["z_min", "z_max"]`: the guide's inner sizes are the box's. A
  radome is its outer form shelled `in`.
- **`open`** names faces of the child left without a wall: the wall
  stops flush with the face, and the hole runs through it. Open faces
  must be flat faces or caps of the child's own shape: a box's faces,
  `start` and `end` of a cylinder, a cone or an extrusion, and of a
  revolve that is less than a whole turn. Other names are refused (400)
  with the faces the child has.
- **Exact** where both offsets in its row are; otherwise refused as for
  offset.
- A tube is a shelled cylinder open at both ends; a coaxial taper whose
  inner and outer radii change differently stays a subtract of two
  cones.
- A wall thicker than half the child is allowed: the shell is then the
  whole child, with a warning.

## Anchors and placing

- Shell and offset nodes have **bounds** anchors, as every node has.
- Their **own features** are the child's, each moved along its normal by
  how far the outer surface moved: `distance` for an offset, `thickness`
  for `side: "out"`, half of it for `centered`, none for `in`. A flange
  placed `by: "z_min"` on a shelled horn's `end` then sits on the wall's
  rim, whatever the thickness.

## In the GUI

- **Toolbar**: *Shell* and *Offset* wrap the selected node, as *New
  boolean* wraps a selection.
- **Inspector**: thickness or distance, side, and the open faces as
  checkboxes from the child's faces.
- **View**: the server makes the surface, as it does for beveled
  booleans: the GUI draws what the model will hold, not a guess of its
  own.

## Phases

1. **Distances**: per shape, with the exactness rules through booleans,
   tested against the point tests.
2. **Offset** in 1D, 2D and 3D, with its issues, its anchors and the
   view's surface.
3. **Shell** with sides and open faces, and the GUI.
4. **Inner radii go.**

## Decided

- **`inner_radius` and `inner_end_radius` go.** A shell gives the tube,
  a subtract the taper with two slopes. Saved projects that use them
  are listed and rewritten once, by a script.
- **`side` is required**, so that no script gets a wall on the side it
  didn't mean.
- **Outer corners are round only**: the exact offset, one way.

## Not proposed

- **Thicken sheet**: our sheets are flat, so a thickened sheet is an
  extrude. It comes with curved sheets (item 4 of the review).
- **Etch bias on boards**: board copper is made from its file, so it
  can't be wrapped in an offset node. A board parameter for it would
  use the same 2D offset; it is proposed with board parameters, if
  asked.
- **Approximate offsets** of what isn't exact: a wrong wall that looks
  right is worse than an issue.
- **The solvers' use of distances** for conformal cells: a separate
  proposal, once the distances exist.
