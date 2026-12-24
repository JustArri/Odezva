# Geometry review: what others offer, what we should do

A survey of EM simulators (CST, HFSS, FEKO, XFdtd, Sonnet, ADS/EMPro,
COMSOL, openEMS, Tidy3D, Meep, Lumerical), general CAD tools (OpenSCAD
and BOSL2, CadQuery/build123d, Onshape, FreeCAD, Fusion, Blender
geometry nodes, Houdini, SDF tools like libfive), and a catalogue of
real RF structures, measured against our tree. CST's pages come from
its offline help; much of the rest is from what we know of those tools
and wants checking before we copy a detail.

## Where we stand

Already strong, nothing to add: patches, filters with tuning screws,
FSS, photonic crystals, coding metasurfaces, log-periodic arrays,
revolved horns and rotary parts, branchline/Wilkinson, KiCad boards.

Our model is right for an agent-first tool: a tree as the data (not a
feature timeline), names rather than indices, exact point tests, errors
that point at a node. Most of what CAD tools have that is worth taking
is a few operation nodes a point-in-solid kernel evaluates exactly, and
anchors that become frames.

## What hurts today

| Structure | Pain | Fix |
|---|---|---|
| Vivaldi, finline, spirals, spline horns, Klopfenstein tapers | edges are formulas or control points, written as hundreds of points | curves in point lists (planned) |
| Pyramidal horn with separate E/H flares, rect-to-circular transitions, OMTs | extrude tapers all sides alike | loft |
| Waveguide twists and non-planar bends, tape helices, cables, ribbon bonds | no sweep along a 3D path | tube / sweep |
| Horn and waveguide walls, radomes, hollow lenses | walls built as booleans of two solids | shell / offset |
| Dishes, offset reflectors, free-form radomes | thin PEC needs a curved surface | curved sheets (planned), thicken |
| Conformal arrays, flex and wearable antennas, bent boards | only flat facets | wrap / bend |
| Metalenses, reflectarrays (size from a simulated lookup table) | no tables, no interpolation, masks are integer states | `interp` tables, per-copy data |
| Via fences on curved lines, sunflower and thinned arrays | copies only on lattices | copies from points / along a curve |
| Luneburg/GRIN lenses that move or copy, phantoms, plasma data | material formulas in global x, y, z only | local-frame formulas, gridded materials |
| Vendor connectors, packages, RCS targets, enclosures | STEP is the format they come in | STEP import |
| A probe or post that should follow a horn throat | shapes and transforms take no anchors | anchors as frames |

## Recommendations

### Foundations (unlock the rest)

1. **Signed distance per node, internal** ([proposal](shell-offset.md)).
   Exact for primitives and
   profiles (taper already computes it in 2D), a bound through
   booleans. Gives offset, shell, thicken and rim bevels, and better
   conformal fill fractions and normals in the 3D solver. No model
   change.
2. **Anchors as frames, and placing nodes on them**
   ([proposal](anchor-frames.md)). Every anchor gives
   origin, normal and spin. A transform may say `at: { anchor, own
   anchor }`, then offset and turn in that frame (BOSL2 `attach`, Onshape
   mate connectors, HFSS face coordinate systems). Every node gets
   bounds anchors in the box vocabulary (`x_max·z_min`, `center`), so
   groups, booleans, meshes and boards anchor too. Cycles refused at
   update. This is also our "work plane": a group placed at an anchor.
   Any node may also opt out of every ancestor's transform, as Godot's
   `top_level` does: its own transform is then in the project's frame,
   while it stays in the tree for order, enabling and tags. To settle in
   the proposal: whether copy nodes still copy it, and what an operand of
   a boolean that opts out means.
3. **Curves through expressions.** The planned `$u` stretch stays the
   only curve form in point lists; splines come as an expression
   function, `spline(u, [...])`, not a second stretch kind. The same
   change brings `interp(table, x)` and tables as parameters, which the
   graded metasurfaces need. One mechanism serves both.
4. **Tilted and curved sheets in the solvers.** Today sheets lie across
   an axis. Curved sheets, wrap/bend of sheets and open meshes as sheets
   all wait on this; it is the expensive part of several items below.

### Operation nodes

5. **Shell and offset** ([proposal](shell-offset.md)). `shell { thickness, side, open: [faces] }` over
   one child, `offset { distance }` for a solid or a profile. Exact
   cases only: erosion through intersect and subtract, dilation through
   union; the rest refused with an issue, never the SDF approximation.
   Also an etch bias (dilation) for optimization over manufacturing.
   *Replaces* `inner_radius` and `inner_end_radius` on cylinders and
   cones: a tube is a shelled cylinder open at both ends.
6. **Loft** ([proposal](tube-loft.md)) over two or more sheets on one axis at rising `at`, equal
   point counts, ruled between them, optional twist. Exact by
   interpolating the profile at the point's height. Extrude stays (one
   sheet, and its taper is an etch angle, not a scaling); no `scale` on
   extrude, since a loft is the one way to scale.
7. **Tube** ([proposal](tube-loft.md)): a solid along a 3D point list (through-arcs, `$u`
   stretches) of a radius, the 3D counterpart of the 2D path; exact as
   distance to segments and arcs. Thick wires and helices go here; the
   thin-wire "make it a cylinder" error points to it. A general sweep of
   any sheet along a path, with twist (waveguide twists), comes later,
   only when asked.
8. **Wrap and bend** as deform nodes (onto a cylinder or a cone by arc
   length; twist about an axis): the point test maps the point back
   analytically. Solids and boards first; sheets after item 4. Ports and
   loads follow through their anchors.

### Data and placement

9. **Copies from a point source**: a point list or table, along a curve
   (count or spacing, turned to the tangent), on a `$u, $v` surface. One
   copy node, no symmetry reduction. Per-copy columns (Houdini
   attributes) *replace* masks and `states` as one form for masks,
   states and tables.
10. **Expressions that read geometry**: `bounds("board").z_max`,
    `anchor("cell/arm", "x_max").x`. Covers what constraints would give,
    deterministically.
11. **Components** (roadmap) with parameters and exposed anchors, so
    instances attach to each other; they may carry ports.
12. **Material fields**: material formulas in the object's own frame
    (a lens that moves or copies keeps its gradient), and a gridded
    material node (voxel phantoms, data from other codes).

### Import and export

13. **STEP/IGES through a helper process** built on OpenCascade, as our
    solvers are separate processes: it tessellates each body into a mesh
    node with its name and color. The kernel stays out of the project
    model.
14. **GDS and DXF onto a layer stack.** A generic stack node (named
    layers, thicknesses as parameters) holding flat profiles per layer,
    reusing the board's stackup. *Possibly replaces* the board's own
    stackup: a KiCad board becomes a stack filled from its file.
15. **Export** of STL and of planar layers as GDS/DXF, beside the
    planned KiCad export.

### Smaller

- Rim bevels on extrudes (`edges: ["end"]`), exact with the inset test.
- An overlap report: overlaps whose winner may not be intended.
- Bond wires as a JEDEC preset over the tube or a wire.

## Declined

- **A B-rep kernel in the core**: failures as "rebuild failed" and faces
  named by kernel index break our rules; import goes through a helper
  instead (item 13).
- **Sketch constraint solvers**: under- and over-constrained states and
  jumps between solutions; agents can't predict them. Expressions,
  anchors and items 10 and the optimizer cover the intent.
- **Selector languages** (`faces(">Z")`): a second way to name a face we
  already name.
- **SDF smooth blends**: the blend radius is no true fillet and changes
  sizes; boolean bevels are exact.
- **Integer priorities** for overlaps: the tree order already decides,
  one way.
- **Work-plane and coordinate-system entities**: a group at an anchor.
- A feature timeline, configurations (sweeps cover them), healing and
  virtual operations.

## Order

Curves with `spline`/`interp` → anchors as frames → signed distance with
shell and offset → tube and loft → point-source copies with per-copy
columns → tilted and curved sheets, then wrap/bend → material fields →
STEP helper, GDS/DXF and the stack node → components.
