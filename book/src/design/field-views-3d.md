# 3D field views

Status: first batch built (2026-12-18): dB scales with clamping, peak
and RMS, VTK export, and arrows, both through the volume (as in CST,
COMSOL's arrow volume or a ParaView glyph filter) and on the planes
(as CFD tools mostly draw them). Phase 2 started the same day:
isosurfaces (6), field lines (7), as lines rather than tubes, and
isolines on planes and flat maps (4), and the field along a line drawn
on a flat map (3). Surface currents and charge (10) are recorded and
shown since the same day. The rest is a proposal. The
candidates for showing 3D field results beyond the cutting planes built so far,
from CST and other tools.

## What there is

A frequency or time monitor over a volume shows on up to three cutting
planes, one per axis, flat or in a 3D view with the objects:

- **Quantities**: a component or the magnitude, and for a snapshot Re,
  Im, |·| or the phase, or the field at a phase, animated over a period.
- **Series**: time series play back frame by frame, or blended between
  frames.
- **Display**: Interpolate blends within each material, leaving
  conductors clear; colormaps; the structure drawn over the field with a
  set opacity.

## What others offer

- **CST** (2D/3D Plot): it maps the complex field to real values as
  instantaneous at a phase, Re, Im, *Maximum* (over the phase), *Average*,
  *RMS*, dB or the phase. Plot types:
  - **Contour**: colors on cut planes ("Fields on Plane", up to four) and
    on the structure's surfaces.
  - **Isolines** and **carpet** (a cut plane raised by its values).
  - **Isosurfaces**.
  - **Arrows**: cones, lines or hedgehogs, on a grid, on mesh cells or on
    surfaces. Length and width can follow the value, and the arrows can
    keep a fixed size on screen while zooming.
  - **Bubbles**: spheres sized by a scalar.
  - **Streamlines** (field lines), seeded on a plane, on picked faces or
    where the field is strong, drawn as tubes.
  - Phase or time animation.
  - Special clamping of the color range.
  - Tools: the field at the cursor, the field along a curve (a 1D plot),
    and integrals over a face.
- **HFSS**: field overlays on picked surfaces or volumes (magnitude,
  vectors), animated over phase; the surface current on metals is the
  usual antenna view.
- **COMSOL**: slice, multislice, isosurface, volume. Arrows in a volume,
  on a surface or along a line. Streamlines, including on surfaces and
  projected onto slices.
- **ParaView / VisIt** (and openEMS, which writes VTK rectilinear grids
  for ParaView):
  - slices, clips and thresholds;
  - contours (isosurfaces);
  - glyphs, and stream tracers with seeds;
  - volume rendering;
  - plot over line;
  - surface line integral convolution (LIC): noise smeared along the
    field lines, so a plane shows the field's direction everywhere.
- **vtk.js** brings volume rendering and surface LIC to the browser, but
  as a second rendering stack beside three.js, which the GUI already uses.

## Candidates

Costs are rough: S days, M about a week, L more, or solver work.

| # | View | What it shows | Cost | Notes |
|---|---|---|---|---|
| 1 | dB and log scales, clamping | weak fields beside strong ones | S | CST dB, special clamping; openEMS recommends a log scale for its dumps |
| 2 | Peak and RMS over the phase | the field's envelope, with no phase to pick | S | E = a + jb: peak² = (A+B)/2 + √(((A−B)/2)² + C²), RMS² = (A+B)/2, with A = a·a, B = b·b, C = a·b |
| 3 | Field at the cursor, field along a line | numbers and 1D cuts | S | the flat map has a readout already; a line drawn on a plane gives a plot |
| 4 | Isolines on planes | levels, printable | S | marching squares on each plane |
| 5 | Arrows | direction and strength, on planes or on a volume grid | M | instanced cones colored by magnitude, length by value or fixed, density setting, none in conductors; animate with phase and time |
| 6 | Isosurfaces | where a value is reached, in 3D | M | marching cubes on the node grid (rectilinear is fine), several levels with transparency; open surfaces at conductors |
| 7 | Streamlines (field lines) | how the field circulates | M | RK4 through the same material-aware interpolation, seeded on a plane or at strong field, drawn as tubes; for a snapshot at a phase |
| 8 | VTK export | everything ParaView, VisIt or PyVista do | S | the job service serves `.vtr` (one grid, components and `grid.materials`) and a `.pvd` series for time or phase frames; suits scripted users |
| 9 | Field on surfaces from monitors | the field just outside objects, on their faces | M | samples a volume monitor at the solids' triangles, offset outward, within the outside material |
| 10 | Surface current monitor | J = n × H and charge on metals, exactly | L | a new monitor quantity: the solver reads H at the edges beside conductor faces; the patch-antenna view; its own design: [Surface currents](surface-currents.md) |
| 11 | LIC on planes | the direction everywhere on a cut | M | a noise texture smeared along the in-plane field; useful in 2D projects too |
| 12 | Volume rendering (volumetric fog) | where the field is, as a glowing cloud | M–L | built as **Fog**: a render option that draws the field as fog, denser and brighter where it is strong; ray marching a 3D texture in a shader with an opacity ramp from the color scale (linear or dB), rectilinear grids through 1D lookup textures of the axes, conductors opaque; plays with the phase like the other views |
| 13 | Bubbles, carpet | — | S | little over 5 and the planes; not worth their buttons |

## Recommendation

1. **First**: 1, 2 and 8 (scales, envelope, VTK export), then 5
   (arrows). They are cheap and the most used: VTK export opens every
   other view to those who want it now, and arrows are the main vector
   view in CST and HFSS.
2. **Then**: 6 and 7 (isosurfaces, streamlines), which share the
   material-aware trilinear sampling with the solvers' monitors, and 3
   and 4.
3. **Surface currents** (10) as a monitor with its own design: the most
   telling view for antennas and circuits, and exact only from the
   solver. 9 can stand in until then.
4. **Built since**: 12, the field as volumetric fog (**Fog**), beside
   arrows, isosurfaces and field lines. Conductors end the rays rather
   than show opaque, as the structure is drawn anyway; the fog draws
   over the structure, so fog in front of metal shows.
5. **Later or not**: 11; skip 13.

All in three.js, which the GUI already uses: instancing, marching cubes
and RK4 tracing are small enough to write. vtk.js would be a second
rendering stack, so it is not proposed.
