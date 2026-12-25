# An HF PCB editor

*Proposal, accepted 2026-12-24.* Asked on 2026-12-23: a geometry editor for the
RF part of a board, meaning its transmission lines, its parts on
footprints and its copper fills. You simulate it here and export it to
KiCad as a component. Another group lays out boards in KiCad with
antennas on them ([KiCad boards](geometry-tree.md#kicad-boards)). This
is the other direction: design the RF block where it is simulated, then
hand it to the board.

## The pain

Today an RF block is drawn either in KiCad or here by hand.

- **In KiCad**: you draw it, save, import it here, run, change it in
  KiCad, and re-import. KiCad doesn't know εr or line impedance beyond
  its calculator, and every change is a round trip. Sweeps and the
  optimizer can tune only what the import made a parameter: thicknesses
  and εr, not a line's width or a stub's length.
- **Here, by hand**: sheets with `path` and `polygon` profiles, one
  `at` per copper layer typed again on every sheet, a box per
  dielectric, and rods for vias. The geometry is parametric and
  sweepable, but nothing knows it is a board. There are no layers,
  nets, clearances, footprints or export. A ground pour around a line
  means drawing its clearance by hand.

## How others do it

- **CST** has no planar drawing in its 3D modeler. Its Design Studio
  has microstrip and stripline *blocks* (line, bend, taper, tee, stubs,
  couplers, via), sized each on its own. They all refer to one
  *Microstrip Reference Block* that holds the substrate. An *Assembly*
  view builds the 3D model from them. The EDA import reads finished
  layouts. Export back is Gerber, DXF or GDSII of cross-sections, with
  no nets and no footprint.
- **ADS and AWR** drive the layout from the schematic. Each model (MLIN,
  MTEE, MCURVE) draws its own artwork. AWR's *Snap Together* keeps
  elements joined when a size changes and marks a face left open. One
  substrate object holds the stackup. Export is artwork: Gerber,
  ODB++, GDSII.
- **HFSS 3D Layout and Sonnet** draw polygons on metal levels over a
  stackup, with ports on trace edges and via fence tools.
- **KiCad** has a line calculator (microstrip, grounded CPW, stripline),
  arc tracks, and the RF-tools plugin. The plugin rounds tracks, makes
  tapers and via fences, and draws a trace clearance as a pour keepout.
  Its footprint wizards draw RF shapes as footprints.
- **Qucs-RFlayout** turns a microstrip schematic into a `.kicad_mod`.
  It is the only tool found that gives a footprint, and it handles
  microstrip only.

What is worth taking: **one stackup** that everything refers to by
layer; **widths from impedance**; **connected ends**, so moving a part
drags its lines; **fences and clearances generated** from a line's path;
and **a footprint out**. What is not worth taking: a library of element
kinds, one per shape. Here the geometry tree already has parametric
traces, polygons, arcs, anchors and arrays, and adding MLIN-like kinds
would be a second way to draw a line.

## A board you draw

An authored board is a **board node without a file**. It has the same
tree as an imported board: layers top down, nets in the copper layers,
vias, and parts. Here you make the children, and they hold what you
draw.

```
board "lna match"                    no source: drawn here
├── F.Cu          board_layer { material, thickness }
│   ├── RF_IN     board_net
│   │   ├── feed      copper { shape: path, width: "microstrip_w(50, pcb_h, pcb_er)" }
│   │   └── stub      copper { shape: path }
│   └── GND       board_net
│       └── pour      zone { outline, clearance: "0.3", connect: "solid" }
├── core          board_layer { material: "FR4", thickness: "pcb_h" }
├── B.Cu          board_layer { … }
│   └── GND       board_net
│       └── plane     zone { outline: board }
├── vias          board_vias
│   └── GND       board_net
│       ├── v1        via { at, drill: "0.3", from: "F.Cu", to: "B.Cu" }
│       └── fence     via_fence { along: "feed", pitch: "1", offset: "1.2" }
└── parts         board_parts
    └── C1        board_part { footprint: "0402", pads: { 1: RF_IN, 2: RF_OUT } }
                  element C1 on it, as on an imported board
```

- **The board node** gives the outline (a polygon, or a box), the place
  in the project (its transform) and nothing else. Without `source`,
  its children are yours: added, renamed, moved, deleted.
- **Layers** are the stackup, the one place heights come from. A layer
  is copper or dielectric, with its material and thickness as
  expressions. Bottom copper sits at z = 0, as on an imported board. A
  dielectric is the outline extruded through its thickness. Nothing
  drawn on a layer gives a height: `at` comes from the layer.
- **Nets** group copper by net on a layer. The net is what clearances,
  connections and the export go by, and it carries the `net:` tag as on
  an imported board.
- **`copper`** is one piece of drawn copper, with any plane shape the
  tree has: `path` (a trace of `width`, round or flat ends, arcs by
  `through`), `polygon` (holes, rounded and cut corners), `circle` and
  `box`. It is a sheet on its layer, or a solid of the layer's
  thickness when the board says so, like an imported board's copper.
  Every point takes an anchor, so a trace starts at a pad (`C1.1`) or
  at another trace's end (`feed.end`) and follows it. A stub is a
  path, a taper is a polygon, and a tee is two paths meeting, so no
  kinds of their own.
- **`zone`** is a fill: its outline (or `board`, the whole outline),
  filled by our rules, so the simulation sees the copper that will be
  built:
  - `clearance` from the copper of every other net on its layer, with
    the clearance's corners round as KiCad makes them;
  - `connect`: `solid` joins its own net's copper, `thermal` joins it by
    spokes (`spoke_width`, `thermal_gap`), and `none` keeps it clear;
  - `min_width`: slivers thinner than this are dropped, as KiCad drops
    them;
  - hatched fills later, with a use.
- **`via`** is a plated hole from one copper layer to another: a rod,
  with the pads at its ends as copper on those layers. **`via_fence`**
  places vias along a `copper` path: rows at `offset` on each side (or
  one side), every `pitch`, from end to end, keeping `clearance` from
  other nets' copper. It is an array that follows the line when the
  line changes.
- **Parts** are footprints with their pads. A footprint comes from:
  - a built-in chip size (`0201`, `0402`, `0603`, `0805`, `1206`) with
    pads to IPC-7351 nominal;
  - a `.kicad_mod` file read into the project, like a part model's file;
  - a `board_part`'s `pads` maps its pad numbers to nets, and it gets
    its element as an imported board's part does: R, L or C by value, a
    maker's Touchstone file by part number, a diode or a multiport
    block, the same [RF parts](board-rf-parts.md) path.

### Widths from impedance

Expression functions give a line's width for an impedance, and its
impedance for a width. They are closed-form, as KiCad's calculator is,
one pair per kind of line:

| Line | Functions | Model |
|---|---|---|
| Microstrip | `microstrip_w(z0, h, er, t?)`, `microstrip_z(w, h, er, t?)` | Hammerstad–Jensen, with thickness |
| Coplanar waveguide (CPW), no ground below | `cpw_w(z0, gap, h, er, t?)`, `cpw_z(w, gap, h, er, t?)` | conformal mapping on a substrate of finite height |
| Grounded CPW (CPWG) | `cpwg_w(z0, gap, h, er, t?)`, `cpwg_z(…)` | conformal mapping with the ground below |
| Stripline, centered | `stripline_w(z0, b, er, t?)`, `stripline_z(…)` | Cohn, with thickness |
| Stripline, offset | `stripline_offset_w(z0, h1, h2, er, t?)`, `…_z(…)` | Wheeler's parallel-plate split |
| Edge-coupled microstrip | `coupled_microstrip_w(z_diff, s, h, er, t?)`, `…_z_odd`, `…_z_even` | Kirschning–Jansen |
| Edge-coupled stripline | `coupled_stripline_w(z_diff, s, b, er, t?)`, `…_z_odd`, `…_z_even` | Cohn |
| Any of them | `eps_eff_microstrip(w, h, er)`, `eps_eff_cpw(…)`, `eps_eff_cpwg(…)` | for lengths in degrees: `lambda_g = c0 / (f √εeff)` |

They are functions like any others, so a width can follow `pcb_h` while
a sweep or the optimizer changes the substrate. The run then says what
the line really is. In the GUI a width field gets a **From impedance…**
helper: pick the kind of line, and it writes the expression from the
layers around it. For CPW and CPWG it writes the gap too, as the
clearance of the ground zone beside the line (phase 2), and for a
CPWG it offers a via fence along it. A coupled pair is two paths at the
spacing `s`, the second anchored beside the first.

### Ports on a drawn board

Ports and elements anchor as they do on any board. A discrete port goes
from a trace's end (`feed.start`) down to the ground layer under it
(`feed.start@B.Cu`). A waveguide port goes on the board's edge across a
line, sized from the line's width and the substrate. Nothing new is
needed beyond anchors on `copper` ends and pads.

## Drawing it

**A layout view** joins the geometry page's 3D view. It is a top-down 2D
canvas of one board, in the GUI.

- The current layer is drawn on top, the others dimmed; layers are shown
  or hidden by their tree nodes.
- **Tools**: trace (click points, double-click to end, its width from the
  layer's default or an impedance), polygon, zone, via, via fence, and
  place a part.
- **Snapping** to the grid, to pad centers and to trace ends. Snapping
  to one writes an **anchor**, not coordinates, so the connection holds
  when the part moves. An end that lies on copper of its net without an
  anchor, or a trace end touching nothing, is flagged, as AWR marks an
  open face.
- **Dragging** a point edits its expression only when the expression is a
  plain number. A point given by a formula or an anchor shows its value
  and is edited in the form, as everywhere else.
- **Clearances** are drawn while editing, from the zone's rules.
- The 3D view and the tree stay as they are. The layout view is one more
  way to see the same nodes, and an agent does all of it through the
  API.

## Footprints from files

Phase 4. A part takes a `.kicad_mod` file's pads as it takes a chip
size's, so an SMA edge connector, a SOT-23 or an LNA's QFN goes on a
drawn board.

```
POST /api/projects/{id}/footprints        { file_name, content }
→ { name: "SOT-23", pads: ["1", "2", "3"] }

board_part "U1" { footprint: { package: "SOT-23", layer: "F.Cu",
                               position, angle,
                               pads: { "1": "RF_IN", "2": "GND", "3": "RF_OUT" } } }
```

- **Read into the project, by its footprint's name.** The file is kept
  in the project's `footprints` under the name the file gives its
  footprint (`SOT-23`), as boards and meshes keep theirs, and `package`
  names it as it names a chip size. A name says what the part is, to
  people and agents, where a hash says nothing. Reading a file of a name
  already kept replaces it, so every part of that package changes; the
  GUI asks first. The chip sizes' names are taken. A footprint still in
  use can't be removed.
- **What is read**: the pads, nothing else. `smd` pads are copper on
  their layer; `thru_hole` pads are copper on every copper layer they
  list (`*.Cu` is all of them) with a plated barrel through the board,
  as a via's; `np_thru_hole` holes, silkscreen, courtyard, fab, mask,
  paste and 3D models are left out, with a note per kind. Pad shapes are
  the ones the board import reads: rectangles, rounded rectangles,
  ovals, circles, trapezoids and custom pads, turned by their own angle.
- **Pads share numbers**: every pad numbered `2` (a SOT-89's tab and its
  pin) is on the net `pads` gives `2`. A pad without a number has no net
  to be on and is left out, with a note.
- **On the bottom** (`layer: "B.Cu"`) the footprint is mirrored in x, as
  KiCad flips it, and its `F.` pads go to `B.Cu`.
- **Anchors and elements** are a chip size's: `U1.3` at its pad's
  center, `U1.3@B.Cu` dropped, and the part's element by value, part
  number, diode or multiport block, its pads named by the file's
  numbers.
- **Units**: the file's millimeters, into the project's units.
- **The GUI**: *Read a footprint file* beside the package choice, which
  lists the chip sizes and the project's footprints.
- **Tests**: a SOT-23 file of our own (not KiCad's library), read and
  placed, a trace anchored to its pad 1; a `.kicad_pcb` holding the same
  footprint, imported, gives the same pads and anchors; a footprint on
  `B.Cu` mirrored; a thru-hole connector's barrel and its pads on both
  layers.

## Out to KiCad

```
GET /api/projects/{id}/geometry/{board}/kicad-footprint
→ "lna_match.kicad_mod"
```

The board becomes one footprint, with each net's copper as pads:

- **Each net's copper on an outer layer is one custom pad** (`smd`,
  `custom` shape, `clearance outline`) holding its pieces, fills
  included, as polygon primitives. The pad is numbered by the net's
  name. KiCad links a pad to a net and keeps clearance from it; copper
  drawn in a footprint as plain graphics has no net and no clearance,
  and would short unseen.
- **Vias are `thru_hole` pads** numbered with their net, so a GND fence
  is part of the GND pad's net.
- **Parts are not in the footprint.** Each part is a footprint of its
  own on the board, and the export lists them, reference, footprint,
  value and position, so they can be placed in KiCad. A footprint
  holding other footprints doesn't exist in KiCad.
- **Keepouts** around the block's outline stop the board's own pours
  from flooding it, unless a zone of ours reaches the outline: that net
  meets the board's pour through its pad.
- The footprint is `board_only` and left out of the BOM.
- The zone is exported as it was filled here, a fixed shape, not as a
  KiCad zone. KiCad's footprints hold no copper zones, and what was
  simulated is what is built.
- **Inner layers** (stripline) don't fit a footprint's `smd` pads. The
  first export takes outer layers only and refuses a board with copper
  inside, saying so. Inner copper comes later, as a `.kicad_pcb` snippet
  or KiCad's per-layer padstacks, once tried in KiCad.

A drawn board's names (nets, references) match the pad numbers and
parts in the export, so a board that places the footprint and is
imported back here sees the same nets.

### The export in detail

Phase 5 builds the above, with these choices:

- **The answer** is JSON: `{ file_name, footprint, parts, notes }`, the
  `.kicad_mod` text, the parts and what was left out. The GUI saves the
  footprint as `<board>.kicad_mod` and shows the parts in a table to
  copy.
- **Frame**: the board's own x and y are the footprint's, its origin the
  footprint's anchor, y turned over as KiCad's runs down. A part's
  position is given in the same frame, so it is placed by entering it
  relative to the footprint.
- **Values are fixed at export**: the current parameter values, as for a
  run. After an optimization, export again.
- **Part pads stay with the parts.** Copper reaching a part's pad stops
  under it; KiCad joins pads of one net that overlap.
- **Solder mask**: the pads have no mask opening, so the lines lie under
  the mask, as traces do. The mask isn't simulated (see below).
- **Format**: KiCad 8's footprint format, which KiCad 8 and 9 read.
- **Nets in KiCad**: a `board_only` footprint's pads take their nets in
  the PCB editor, by hand. With the footprint the export writes a
  **symbol** (`.kicad_sym`), one pin per net, named and numbered as the
  pads are, so the block goes in the schematic, takes its nets from its
  wires, and stays in step through *Update PCB from Schematic*. The
  footprint is then left out of the BOM but not `board_only`.
- **A net in pieces** that don't touch on a layer gives a pad per piece,
  numbered alike: a custom pad is one piece, and KiCad allows pads of
  one number. Copper on inner layers is refused, saying so.
- **The test, end to end**: a matching network drawn here (a line, a
  stub, a 0402 and a fenced ground) is exported; the test writes a
  `.kicad_pcb` with the same stackup that places the footprint and the
  part, as KiCad would save it, imports it, and runs both: S of the
  imported board within 0.5 dB and 2° of the drawn one's to 6 GHz. The
  footprint and symbol are also opened in KiCad by hand, once, and what
  KiCad's DRC says is recorded.

## Where it can mislead

- **The formulas are approximate**: about 1% for microstrip in their
  range, worse for thick copper, narrow gaps or high εr. They set a
  starting width, and the run is the answer.
- **Our fill and KiCad's differ**: KiCad would refill a zone with its own
  rules. Exporting our fill as pad copper avoids this, but a board whose
  rules then change in KiCad no longer matches.
- **A footprint's pad is one net.** A block that joins two nets, such as
  a ground split, needs `net_tie_pad_groups` in the export. It is given
  when two nets of the board touch.
- **The solder mask** isn't in the model. Over a microstrip it lowers
  the impedance by a few percent (more for coupled lines); a mask layer
  as a thin dielectric on a drawn board waits for a use.

## Phases

1. **Drawn boards**: a board without a source; layers, nets, `copper`,
   `via` and parts with built-in chip footprints, anchors on ends and
   pads, the impedance functions for every kind of line. API and tree
   forms. Tests: a drawn
   microstrip line matched to a port, its S11 low and its impedance by
   TDR near `microstrip_z`; a drawn board and the same board written as
   a `.kicad_pcb` and imported give the same model.
2. **Zones and fences**: fills with clearance, thermal spokes and
   `min_width`; `via_fence`. Tests: a CPW and a grounded CPW drawn with
   zones (the CPWG with a fence) against `cpw_z` and `cpwg_z`; an
   edge-coupled pair's odd and even impedances; a thermal connection's
   spokes.
3. **The layout view** in the GUI: layers, tools, snapping to anchors,
   open ends flagged.
4. **Footprints from files**: `.kicad_mod` read into the project, its
   pads anchored, mapped to nets.
5. **The KiCad export**: custom pads per net, vias as pads, keepouts,
   the parts list. Tried end to end: a matching network drawn here,
   exported, placed on a KiCad board, imported back and run, its S
   against the drawn board's.

## Not proposed

- **A library of element kinds** (MLIN, MTEE, MCURVE). Paths, polygons
  and anchors draw them all, and expressions give their sizes.
- **Schematic-driven layout**: there is no schematic here, and a
  netlist [circuit](circuits.md) is an element's inside, not a layout.
- **Gerber, ODB++ or GDSII export**: KiCad is the target, and it writes
  them.
- **Drawing on an imported board**: an antenna drawn onto a real board,
  in context. The imported children are read-only, and the drawn copper
  would be in both places once the board took the footprint. Revisit
  with a use, as drawn nodes on an imported board that the export
  leaves out once KiCad has them.
- **Autorouting and DRC**: the export's pads keep KiCad's DRC working
  on the board.

## Decided

Accepted as written on 2026-12-24:

1. **A board without a file** is the drawn board, one node kind for
   both, not a node kind of its own.
2. **No element kinds**: lines and stubs are drawn as paths and
   polygons, sized by expressions and the impedance functions.
3. **The layout view** is a 2D canvas beside the 3D view, not drawing in
   the 3D view.
4. **The export is custom pads per net** with the fill fixed, outer
   layers first.

Accepted as written on 2026-12-25:

5. **Footprint files are kept by their footprint's name**, which
   `package` names as it names a chip size; only pads are read.
6. **The export writes a symbol** with one pin per net beside the
   footprint, so the block takes its nets from the schematic.

## As built

Phase 1, drawn boards and the line functions:

- **Anchors** sit on a path's ends only, `start` and `end` on copper,
  and on a via's or a part's `position`; a polygon's points take
  numbers. A path's ends are where a line joins a pad or another line,
  and one way of joining is enough. The drop to another layer is there
  for copper as for pads (`feed.start@B.Cu`), so a port needs nothing
  more.
- **A drawn part gets no element by itself**: there is no value or part
  number to give it one, so it is added from pad to pad, as any element.
- **Copper is a sheet** with its layer's thickness for σ·t. Copper as a
  solid of the layer's thickness waits for a use, as it does for
  imported boards.
- **The coupled lines' functions take no thickness.** The coupled
  microstrip is Garg and Bahl's, not Kirschning and Jansen's: checked
  against a quasi-static solve of the pair, it is within 5 % to a gap of
  2h, and fades to the single line past it. The offset stripline is two
  centered striplines in parallel.
- **The tests**: a drawn 50 Ω microstrip on 1.524 mm, εr 3.66, between
  discrete ports from its ends to the ground under them, gives 48.0 Ω
  at 1 GHz from its S11 and S21 (|S11| −28 dB), and the same line drawn
  for 30 Ω gives 29.0 Ω; a drawn board and the same board in a
  `.kicad_pcb` fill the same points.
- **The GUI** has forms per node and a *Draw a board* button; drawing in
  a layout view is phase 3.

Phase 2, zones and via fences:

- **A zone's fill is computed here**, by clipping plane regions in a
  module of our own: its outline (or the board's) less other nets'
  copper grown by the clearance, a stadium along each edge so the
  corners come out round, then `min_width` as an opening (shrunk by half
  of it and grown back), then the spokes. A fill in pieces is a sheet
  per piece. Islands of the fill that touch none of its net's copper
  stay; dropping them, as KiCad does by default, waits for a use.
- **Zones on one layer** clear the zones of other nets before them in the
  tree: the tree's order is KiCad's priority.
- **Thermal spokes** go to pads and vias only, four along the pad's axes,
  a via's along x and y; traces join a thermal zone solid.
- **Disabled copper** is nothing a zone or a fence keeps clear of.
- **A fence reaches its line's ends.** A port on the domain's face needs
  the line to go on past the fence, as a short piece anchored to it.
  Margins at the ends wait for a use.
- **The tests**: the pour clears its 0.3 mm beside a line, follows the
  line when it widens, stops clearing a disabled one, and joins a
  capacitor's pads by spokes; a fence puts its rows 1.5 mm off the line
  and says so when its clearance leaves no via. On the GPU, by TDR from
  a pulse to 10 GHz on 76 mm lines, flat between the ports:

  | Line | Drawn for | Formula | Quasi-static | FDTD, gap ½ cell | FDTD, gap 4 cells |
  |---|---|---|---|---|---|
  | CPWG, gap 0.3, fenced | 50 Ω | 50 | 49.9 | 41.8 | 47.3 |
  | CPW, gap 0.3 | 50 Ω | 50 | | | 47.6 |
  | coupled microstrip, odd | 100 Ω diff. | 50.0 | 49.8 | 34.1 | 47.1 |
  | coupled microstrip, even | | 87.5 | 86.0 | 77.3 | 84.8 |

  The formulas hold; what is left is the mesh. A gap of 0.3 mm in cells
  of 0.5 mm reads 15–30 % low, and needs a mesh rule on the line
  (`edge_step` 0.075 mm here). Refining narrow gaps between conductors
  by itself would help every coplanar and coupled line.
- **Waveguide ports** refuse a copper sheet that ends exactly on their
  face (see the pitfalls), so these runs used discrete ports and TDR.

Phase 3, the layout view:

- **It replaces the 3D view** while it is on, rather than sharing the
  page with it: a layout needs the room, and the 3D view is one click
  away.
- **Anchors are snapped to on ends only**, as the tree takes them: a
  trace's first and last points, a via's or a part's position. A middle
  point snaps to the same places but keeps numbers.
- **When a pad and a trace end lie on one point**, snapping writes the
  pad, which is what the trace means to follow.
- **Drawing writes the same nodes** the forms and the API write; the
  layout has no state of its own beyond the tool, the layer and the net.
- **Not yet**: rubber-band selection, moving whole pieces, and editing
  arcs (`through`) by dragging.

Phase 4, footprints from files:

- **The file is kept whole**, as a board's is, and read again when the
  model is built (once per text), so a project carries what it was made
  from and a newer reader reads more of it.
- **A part's other side** is the outer copper layer across the board
  from its own: a file's `B.Cu` pads on a part on `F.Cu` go to the
  bottom layer, whatever the stack's layers are named.
- **A plated pad's barrel** spans the board's outer copper layers, with
  the pad's larger side as its size, and is drawn as a via's.
- **Tested** against the board import: the same footprint, one rounded
  pad, one turned pad, one plated pad and an unplated hole, read from a
  file onto a drawn board and imported inside a `.kicad_pcb`, gives the
  same copper and barrels sampled on a 0.1 mm grid, and the same pad
  anchors; on `B.Cu` its pad 1 goes to +x.

Phase 5, the KiCad export:

- **The symbol's file goes with the footprint's** in one answer,
  `symbol_file_name` and `symbol` beside `file_name` and `footprint`, so
  the GUI saves both at once.
- **A custom pad's anchor** is a 0.01 mm circle well inside its piece:
  the middle of the widest run across the piece at its middle height.
  KiCad draws a custom pad as its anchor joined with its primitives, so
  a larger anchor would add copper.
- **Pieces with holes** go out as one ring cut into each hole, as KiCad
  writes its fills. Reading them back showed that our import took such
  rings for crossing polygons, KiCad's own fills too; it now splits them
  (see [pitfalls](pitfalls.md)).
- **Part values** come from each part's element: its part number, or
  its R, L and C with SI prefixes (`1pF`).
- **No keepout gap**: the keepout covers the outline exactly, so a
  board's pour stops at the block's edge and meets our pads there.
- **Not yet**: net ties where two nets touch, blind vias (left out with
  a note), and placing parts on `B.Cu` checked in KiCad.
- **Tested**: a matching network (a fenced feed, a 0402 in series, a
  line with an open stub, ground pours on both sides) exported, placed
  in a `.kicad_pcb` by the parts list as KiCad would save it, and
  imported, fills the same copper and barrels on a 0.1 mm grid, with
  the same nets on the parts' pads
  (`a_drawn_board_exported_and_placed_in_kicad_imports_as_the_same_copper`).
  Run on the GPU (40 cells per wavelength, 1–6 GHz at 101 points), both
  boards' S agree within 0.41 dB and 1.4° in S21 and 0.71 dB and 4.2° in
  S11, short of the 0.5 dB and 2° hoped for, except at three
  one-point spikes, at 2.00, 2.35 and 5.45 GHz, that both boards show
  with different heights. Getting there took two fixes and a script
  error found (see [pitfalls](pitfalls.md)): element ends now win
  over nearby geometry in the mesh, and a custom pad's anchor inside
  its primitives no longer imports as a speck that made the imported
  board's cells 10 µm.

The short and clearance check, after phase 5:

- **Warnings, not issues**: a short in a model may be meant (a ground
  split joined on purpose, a test of what a short does), and the run
  shows what it does. The model's `warnings` already held what runs but
  may mislead, so no severity was added to issues.
- **One clearance per board**, 0.2 mm by default, KiCad's default net
  class. Net classes, and clearances per net pair, wait for a use.
- **Zones and fences are judged by shorts only.** Each keeps its own
  clearance, which may be under the board's on purpose (a pour close to
  a coplanar line); a gap a zone made can't be a mistake of drawing.
- **Each pair once**, on its first node, at its narrowest: a zone in
  pieces or a via across layers reports one warning per neighbor.
- **Tested**: the matching network warns of nothing; a strip over its
  feed is a short, one 0.1 mm off it a gap, a via of another net on it
  a short on F.Cu but none on B.Cu, where the plane keeps clear; a
  clearance of 0.05 mm clears the gap and keeps the shorts. A browser
  test checks that the layout's cross follows the clearance as it
  changes.
