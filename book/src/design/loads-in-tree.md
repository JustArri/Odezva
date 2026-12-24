# Elements, excitations and outputs in the geometry tree

*Proposal, 2026-12-24; option B chosen, all five phases built.* A KiCad board's parts now hold their lumped
elements, and the question is how far to take that: should elements,
excitations and outputs ("loads") become nodes of the geometry tree?

## Where it stands

- Each load has an optional `placing.parent`: the node it belongs to.
  Its points are in that node's frame, it moves and copies with it,
  leaves the model when the node is disabled or a setup leaves it out,
  and goes when the node is deleted with its contents.
- The tree already lists a node's loads under it, as plain rows: a
  click jumps to the load's own section (Elements, Excitations,
  Outputs). Loads without a parent show only in their sections.
- Loads keep their own collections and ids. Results, setups' `disabled`
  lists, sweeps and optimizations name them by those ids; outputs name
  the excitations they record.
- Loads take no tags, cannot be hidden from the tree, and are moved into
  a node only by editing `placing.parent` in their forms.

## How others do it

- **CST** keeps separate root folders in one navigation tree:
  Components, Wires, Ports, Lumped Elements, Monitors. Elements live in
  their own folders, not under the solids they touch; a mixed selection
  across these folders is allowed.
- **HFSS** and **COMSOL** keep excitations and boundaries apart from
  the geometry, assigned to faces or selections of it.
- **openEMS** (CSXCAD) is the one that merges: everything is a
  property (a material, an excitation, a lumped element, a probe) that
  holds primitives.

None puts ports and elements inside the solid hierarchy itself; CST
comes closest to a single tree, and it is a tree of folders by kind.

## Options

**A. One tree of everything.** Loads become node kinds. One id space,
one tree API.
- Gains: one way to move, tag, copy, disable anything.
- Costs: every load's id changes meaning, and with it results, setups,
  sweeps, optimizations, the job snapshot and every solver's input; the
  sections (Elements, Excitations, Outputs) lose their lists; outputs
  that name excitations name nodes. It blurs the
  [project model](project-model.md)'s split between what is built (the
  geometry) and what drives and records it. Too much for what it
  buys.

**B. One tree view, separate collections (recommended).** Loads stay
entities of their own; `placing.parent` is the tree's link, as now. The
tree becomes the place to arrange and switch them:
- every load shows in the tree, those without a parent at the top,
  after the nodes, each with its kind's icon;
- a load row selects the load and shows its form in the geometry page's
  form pane, the same form its section shows, without leaving the tree;
- dragging a load onto a node sets its parent, onto the empty space
  clears it; its points stay where they are, rewritten in the new frame
  (as moving a node keeps its place) or kept as written, by a choice;
- the row toggles (hide, click-through, enable) and the batch bar work
  on loads as on nodes, mixed selections too; `enabled` comes to
  excitations and outputs (elements first), so the project can switch
  them off as it does nodes, not only setups;
- loads take tags, and a tag reaches the loads inside a tagged node as
  it reaches its nodes, so `net:/RF` or a group's tag switches the
  elements and ports on it with it;
- "Add element / port / monitor here" on a node's row creates one with
  that parent and, where the node has anchors, its points on them.

**C. Loads as node kinds that reference the entity.** A thin
`load` node pointing to an element id. Two things to keep in step, and
two ways to say "this element belongs here": refused, as the project
keeps one way of doing a thing.

## Recommendation

B, in phases, each small and useful on its own:

1. **Tree rows for every load**, top-level ones included; selecting one
   opens its form in the geometry page; hide and click-through on load
   rows (the views already hide devices by `elements/3` keys).
2. **Drag to re-parent**, with the frame choice, and Alt+↑/↓ order
   among a node's loads.
3. **`enabled` on loads** and the batch bar over mixed selections.
4. **Tags on loads**, through tagged nodes too; setups' `disabled.tags`
   reach them.
5. **Add here** from a node's row, anchored where it can be.

The API changes little: `placing.parent` and its patch already exist;
phases 3 and 4 add `enabled` and `tags` to loads' inputs and patches,
and `GET …/geometry?tag=` lists the loads of a tag as well.

## Decided

- Outputs are in the tree like elements and excitations; those in no
  node sit at the bottom.
- The tree is the one place: the Elements, Excitations and Outputs
  sections are gone from the menu, and their links open the geometry
  with the load selected (`?load=elements/3`).
- Filters above the tree list or leave out the geometry, elements,
  excitations and outputs; with the geometry left out, the nodes that
  hold a listed load stay, opened.
- A node's loads come after its child nodes, grouped by kind.

- Dragging a load into another node keeps its points as written, now in
  the new node's frame, as the form's *In node* does: anchored points
  name their anchors, which a rewrite in another frame could not keep.
- A node's loads keep their collections' order; there is no Alt+↑/↓
  among them.
- *Add here* puts a new load with points in the selected node at the
  node's origin, rather than on an anchor: which feature suits depends
  on the kind of node and load, and the form anchors it in one step.
