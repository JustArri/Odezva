# A board as a node tree

*Decided 2026-12-24.* A KiCad board was one node holding everything:
the materials of its layers, their thicknesses, the layers and nets it
leaves out, and whether its parts become elements. Layers and nets were
tags with nothing stored. It now opens into child nodes, so the geometry
tree does for a board what it does for anything: enable and disable,
show and hide, tags, setups that leave things out, anchors.

```
board "rf"           { source }                         its file, its transform
├── F.Cu             board_layer { material, thickness? }  copper layer
│   ├── GND          board_net { net: "GND" }              tags net:GND
│   └── BTN_USR      board_net { net: "/BTN_USR" }         tags net:/BTN_USR
├── dielectric 1     board_layer { material, thickness? }
├── B.Cu             board_layer { … }
│   └── GND          board_net { net: "GND" }
├── vias             board_vias { }                        plated holes
│   └── GND          board_net { net: "GND" }
└── parts            board_parts { }
    ├── C16          board_part { reference: "C16" }        element C16 on it
    └── U1           board_part { reference: "U1" }
```

- **Layers** come in the stackup's order, top down, named as KiCad
  names them. A layer holds its material (a copper layer's copper, a
  dielectric's material) and, when given, its thickness in place of the
  file's: an expression like any other, `pcb_h_dielectric_1` when the
  import makes parameters. Layer nodes carry the tag `layer:<name>`.
- **Nets** are the copper of one net on one layer: tracks, arcs, zones,
  pads and drawn copper. A net node is named by its net, its path
  separators turned into `∕` (`/BTN_USR` is `BTN_USR`, `/rf/out` is
  `rf∕out`), copper of no net `no net`; `net` keeps the net's name as
  KiCad gives it. Net nodes carry the tag `net:<net>`, so one tag
  reaches a net on every layer and in the vias.
- **Vias**, every plated hole as a copper rod between its layers, are a
  group of their own, by net, so they can be shown, hidden or left out
  apart from the copper they join.
- **Parts** are the footprints, one node each, named by reference. A
  two-pad resistor, inductor or capacitor gets its lumped element on its
  part node, as before from its simulation fields or its value; the
  part's other choices (an S-parameter file, a diode) will go on the
  same node. A disabled part takes its element out.
- **The children replace the board's fields**, one way: a disabled
  layer, net or part in place of `leave_out`, a layer's material and
  thickness in place of `dielectrics`, `copper` and `stackup`, parts
  always made in place of `components`.
- **Re-import keeps the children by name**: a layer, net or part still
  there keeps its settings (enabled, tags, material, thickness); new ones
  come enabled; gone ones go, with a note. Elements on parts are made
  again.
- The import makes and re-import updates the children; a request cannot
  create, delete, move or rename one, nor give it a transform. They take
  `enabled`, `tags`, and on a layer `material` and `thickness`.
- Pads still anchor on the board: `J1.1`, `J1.1@B.Cu`.
