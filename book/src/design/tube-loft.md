# Tube and loft

*Proposal, accepted and built 2026-12-24*; the geometry page documents
the [tube](../project/geometry.md#tubes) and the
[loft](../project/geometry.md#lofts) as built. Where the build differs:
a ring's closing corner takes its fillet on its first point; a circle's
quarters start at 225°, where a box's corners start, not at 45°; a
loft's copy nodes may only move their sheets along its axis; the GUI
draws a loft from the server's surface rather than its own strips, and
the inspector shows no point counts (the issue names them); the thin-wire
refusal comes from the solver, so *Make a tube* lives in the wire's
inspector only. Items 6 and 7 of the [geometry review](geometry-review.md):
a `tube` shape, a solid of a radius along a 3D line, and a `loft` node,
a solid ruled between sheets.

## The pain

- **Thick wires have no shape.** A wire's radius must stay below the
  cell; above it the model says "make it a cylinder". A thick helix, a
  bent feed rod or a coaxial line with a bend is then a chain of
  cylinders whose ends gape or overlap at every bend, and a helix of
  four turns is a copy node of 64 rotated cylinders, each slightly
  wrong.
- **Pipes don't bend.** A coaxial line or a waveguide feed that turns a
  corner is drawn as straight pieces and torus sectors, each placed by
  hand so that they meet.
- **Profiles can't change along the length.** A horn from a rectangular
  waveguide to a square aperture of other proportions, a transition
  from a rectangular guide to a circular one, or a twisted waveguide
  section is none of extrude, revolve or cone. Extrude's taper moves
  every side by the same distance, so it can't scale one way more than
  the other.

**How others do it.**
- **CST**: *Bond wire* and *Wire from curve* make thin wires that the
  solver treats in a simplified way, and *Convert wire to solid* turns
  one into a solid. *Sweep curve along path* sweeps a closed profile
  along a curve, with a twist and a taper angle. *Loft curves* passes a
  free-form surface through two or more profile curves, optionally
  along a path, with *minimize twist*. *Loft* between two picked faces
  has a smoothness setting, made of splines.
- **HFSS** sweeps along a path and around an axis; **Onshape** and
  **Fusion** loft through profiles with guide rails and end
  conditions; **OpenSCAD** has neither and leaves them to libraries
  that hull or polyhedron by hand.
- All of them match the profiles' points themselves (by arc length or a
  smoothing fit), which is where lofts twist unexpectedly and why
  *minimize twist* exists.

We take a tube as the swept circle only, the one sweep the targets need
often (wires, rods, pipes, helices); and a loft as ruled between
profiles whose points match one to one, by the order they are written.
Nothing is matched or smoothed behind the script's back.

## Tube

```
tube { points: [Vertex], radius, ends? }      3D: every point within radius of the line
```

```json
{ "kind": "object", "name": "helix", "material": 1,
  "shape": { "type": "tube", "radius": "0.8",
             "points": [{ "x": "r * cos(8 * PI * $u)", "y": "r * sin(8 * PI * $u)",
                          "z": "h * $u", "u": { "segments": 64 } }] } }
```

- A **tube** is the 3D counterpart of the 2D [path](../project/geometry.md):
  the points within `radius` of the line through its points. Points are
  `{ x, y, z }`; the line needs two at least, after stretches.
- Its points take **`through`** (an arc from the previous point, as in
  2D), **stretches** (`u`, so a helix or a spiral is one entry), and
  **`fillet`**: a fillet rounds the *line's* corner with an arc of that
  radius, a pipe's bend radius. `chamfer` is refused. A fillet below
  the tube's radius is allowed and folds the inner side of the bend, as
  a real pipe bent that tightly would.
- **`ends`** is `"round"` (the default, as for a path) or `"flat"`, cut
  square to the line. A line that closes on itself (its last point on
  its first) is a ring and takes no ends.
- **Corners** without a fillet are round on the outside, as a path's
  are: a sphere at the joint.
- **Distance**: to the line, less the radius, exact outside always. The
  segments, arcs and their ends are measured in closed form, so the
  point test and the distance agree.
- **Offset and shell act on the radius**: an offset of `d` is the same
  line with radius `radius + d`; a shell's wall lies between two radii.
  Where the line is smooth and keeps its parts more than `2·radius`
  apart, this is the exact offset, so it is no new rule there. At a
  corner without a fillet it differs only in the crease on the inner
  side, where it keeps the wall as even as a mitered pipe; the exact
  erosion would leave a sliver of extra metal there. A line whose parts
  come closer than `2·radius` (not neighbors) is a `tube_crossing`
  warning, since its inside is then the union of overlapping pieces. A
  bent coaxial line is then a tube shelled `in`, open at its flat ends,
  around a thinner tube on the same points.
- **Open faces** for a shell: `start` and `end`, when `ends` is
  `"flat"`.
- **Anchors**: `start` and `end` at the line's ends, their normals along
  the line, outward; `middle` halfway along it by length, its normal
  along the line. As a wire's, so a port that fed a thin wire feeds the
  tube that replaces it.
- In 2D a tube is refused (`dimension_mismatch`): a path is the 2D one.

## Wires and tubes

- The thin-wire refusal ("make it a cylinder") says "make it a tube"
  instead.
- *Make a tube* on a wire, in the GUI and as `POST
  /geometry/{node}/tube`, replaces the wire by an object with a tube of
  the same points, radius and material, keeping its name, place in the
  tree, transform and tags. A wire along the axes gets its staircase
  corners as points. The reverse isn't offered: a tube's radius may be
  anything, and a wire's is checked against the mesh.

## Loft

```
loft { material, twist?, origin? }      two or more sheets on one axis, 3D
```

```json
{ "kind": "loft", "name": "horn", "material": 1,
  "children": [
    { "kind": "sheet", "name": "throat", "axis": "z", "at": "0",
      "profile": { "type": "box", "min": { "x": "-a/2", "y": "-b/2" }, "max": { "x": "a/2", "y": "b/2" } } },
    { "kind": "sheet", "name": "mouth", "axis": "z", "at": "L",
      "profile": { "type": "box", "min": { "x": "-A/2", "y": "-B/2" }, "max": { "x": "A/2", "y": "B/2" } } } ] }
```

- A **loft** fills the solid ruled between its sheets: between two
  sheets next in height, each point of the one runs straight to the
  matching point of the other. As for extrude and revolve, the node
  holds the material and the sheets take none.
- The sheets lie across **one axis** at **rising `at`**, in the tree's
  order: a loft whose sheets differ in axis, or whose `at` doesn't rise,
  is an `invalid_shape` issue naming the sheet. A copy node among the
  children counts as its copies, in order, so an array of 16 sheets
  whose sizes come from `spline(...)` over a [table](tables.md) makes a
  smooth horn, with no smoothing setting of the loft's own.
- **Points match one to one**, in the order written. Each profile is
  turned into its point list first: a box into its four corners from
  `min` counterclockwise; a circle into four quarter arcs, starting at
  45° so that they match a box's corners; a polygon, with its fillets
  and chamfers made into points and arcs, and its stretches sampled.
  Every sheet must then give as many points, and as many holes with as
  many points each (`invalid_shape` otherwise, naming the counts).
  Points of a profile drawn clockwise are reversed, keeping the first.
- **Arcs**: an edge that is an arc on either sheet is an arc at every
  height between, its start, middle and end interpolated; a straight
  edge counts as an arc through its middle. So a box lofted into a
  circle rounds its sides gradually.
- An ellipse, a ring or a path as a profile is refused, with the reason:
  an ellipse isn't made of arcs (draw it as a stretch), a ring's sector
  and a path have no single outline to match.
- **`twist`**, an angle in degrees, turns the profile about the line
  along the axis through `origin` (as a revolve's), growing evenly with
  height from 0 at the first sheet to `twist` at the last. A twisted
  waveguide is a loft of two equal rectangles with `twist: "90"`.
- **The point test** is exact: a point is inside when it lies inside the
  profile interpolated at its height, turned back by the twist there.
- **Distance**: only bounded, from the in-plane distance and the
  sides' slope, so an offset or a shell of a loft is refused
  (`unsupported`), as for any inexact shape. A loft's walls are a
  subtract of two lofts; growing sheets in their plane for this is not
  proposed.
- **Anchors**: its bounds, and `start` and `end`, the centers of its
  first and last profile with their normals out along the axis. The
  sheets inside keep their own features.

## Extrude stays

Extrude keeps one sheet and its taper, which moves every side by the
same distance, as an etch does. It gets no `scale`: a loft is the one
way to scale a profile. An extrude is not rewritten as a loft.

## Solvers

- Both are solids for the solvers: the model gives a tube as a shape
  and a loft as an outline over its sheets, as for extrude. The 3D FDTD
  takes them through its point test; its mesh refinement near curved
  metal sees a tube's radius, and a loft's arcs at each end.
- No solver change is needed beyond the point tests and the curvature
  each reports.

## In the GUI

- **Tube**: a shape in the object picker, its points edited as a wire's
  are, with `through`, `fillet` and stretches; drawn along the sampled
  line, with joints and ends.
- **Loft**: *Loft* in the tree's toolbar wraps the selected sheets, as
  *New boolean* wraps a selection; the inspector shows `twist` and
  `origin`, and the point counts of each sheet when they don't match.
  Drawn as strips between the sheets' point lists, sampled alike.
- **Wire**: *Make a tube* in its inspector, and in the thin-wire issue.

## Phases

1. **Tube** in the core: shape, point test, distance, offset and shell
   by radius, anchors, the warning; the GUI's shape and drawing.
2. **Wires to tubes**: the refusal's text, the route and the GUI
   action.
3. **Loft** in the core: matching, arcs, twist, point test, anchors,
   issues; the GUI's toolbar, inspector and drawing.

## Decided

- **A tube's offset and shell go by its radius**, so a helix drawn as a
  stretch gets walls; at a corner without a fillet this keeps the wall
  even, as a mitered pipe does.
- **Fillets on a tube's points** are bend radii. Whether the 2D path
  takes them too is left for when it is asked.
- **A loft's child copy nodes count as their copies.**

## Not proposed

- **A general sweep** of any profile along a path, with twist and
  taper: when asked, as the review says. A tube covers wires, rods,
  pipes and helices; a loft covers twists and transitions along a
  straight axis.
- **Smooth lofts** through splines across sheets: an array of sheets
  over a table gives the same without a second setting.
- **Point matching by arc length** or *minimize twist*: points match as
  written, one way, so a script sees what it gets.
- **Bond wire presets** (JEDEC): later, over the tube.
- **Offsets of lofts**: they need a distance that the ruled surface
  doesn't give in closed form.
