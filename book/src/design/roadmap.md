# Roadmap

What is still to build, in the order we mean to build it. Each feature
gets its own design page before it is built, as the loss tangent and the
conversion results did. This page lists what is left; the other pages say
how what exists works.

Status: written 2026-12-15. Update it as features land or plans change.

## 1. Circuit elements and ports

The next features: they make 1D useful for circuits and antennas, and they
are the base for the same features in 2D and 3D.

1. **Lumped elements.** An R, L and C, in series or in parallel, at one
   place. In 1D a lumped element is a sheet across the domain at one z,
   its impedance per square; in 2D and 3D it sits on an edge between two
   points. The values are expressions and may vary in time, giving
   switches (R(t)) and varactors (C(t)), the parts of parametric
   circuits. Design: [Lumped elements](lumped-elements.md). Done in 1D
   (2026-12-15); left for 2D and 3D.
2. **Discrete ports.** A lumped element with a source: a current sheet in
   1D, a gap source in 3D, with an internal impedance (50 Ω by default)
   that S-parameters are referred to. In 1D it sits inside the domain and
   launches waves both ways. Design: [Discrete ports](discrete-ports.md).
   Done in 1D (2026-12-15), with face ports renamed waveguide ports.
   Diodes take their bias themselves (see 3).
3. **Diode element.** A fixed device model, as in MWS and SPICE, not
   values that depend on the element's voltage: a `diode` circuit beside
   `rlc` with the SPICE level-1 parameters (IS, N, RS, CJO, VJ, M, FC, TT,
   BV). Parameters are ordinary fields, constant or varying with `$t`, so
   the expression engine does not change. The model gives its current, its
   junction charge q(V) and their derivatives in native code; each step
   solves the element's node with a few Newton iterations, with SPICE's
   voltage limiting. Its books separate what RS and the junction dissipate
   from what the junction charge stores. In 1D a nonlinear sheet is an
   array of diodes, so it takes a `pitch`: each diode sees V = E·pitch and
   carries J·pitch. Needs discrete ports for bias, and absolute port
   spectra and harmonics as results, since S-parameters do not hold for
   nonlinear runs. The same model is a device of the circuit solver below.
   Design: [Diodes](diodes.md). Done in 1D (2026-12-15), with a bias on
   the diode (a current or a voltage) that runs solve around (2026-12-15).
   With a temperature, a shunt conductance and a parallel capacitance it
   reproduces CST's diode (2026-12-15), and absolute port spectra
   show what it sends to DC and harmonics ([port signals](port-signals.md),
   2026-12-16).
4. **Efficiencies.** Radiation efficiency (radiated / accepted) and total
   efficiency (radiated / incident) per frequency, from the energy balance.
   They mean something once a discrete port radiates through open faces.
   In a time-varying run, the modulation counts in the accepted power.
   Design: [Efficiencies](efficiencies.md). Done (2026-12-15).
5. **Reference planes for waveguide ports.** The face ports are waveguide
   ports with TEM modes, all 1D has. A distance to the reference plane
   de-embeds a length of line from the S-parameters. Design:
   [Reference planes](reference-planes.md). Done (2026-12-16).

## 2. Network results

What an RF user expects first; cheap once the ports exist.

- **Port signals as an output**: done (2026-12-16), with their absolute
  spectra ([design](port-signals.md)).
- **Z and Y matrices** and **renormalizing S** after the run: done
  (2026-12-16), as a request on a finished job
  ([design](network-parameters.md)).
- **Touchstone export** of S, Z and Y: done (2026-12-16), version 1 and
  2.0 ([design](touchstone.md)).
- **TDR**: done (2026-12-16), as the impedance profile of
  [port signals](tdr.md) driven with DC content.
- **Q factor and resonance frequency**: done (2026-12-16), as
  [resonances](resonances.md) fitted to stored time signals, in a result
  type that later spectral fits and eigenmode solvers will share.
- **Plots of dispersive fits**: done (2026-12-16), as every material's
  response over frequency beside its loss tangent's model and given values
  ([design](dispersion-plots.md)).
- **Extrapolating short runs**: done (2026-12-16), as an early stop
  that completes the spectra from the fitted modes
  ([design](extrapolation.md)).

Done: the S-matrix, group delay, VSWR, impedance and the Smith chart as
views of complex results.

## 3. Time-varying results

Left from the [conversion results](conversion.md):

- **Tone sweeps** over several runs, for signals as wide as f_m or wider,
  where the orders overlap (`sidebands_overlap`): done (2026-12-16), as a
  setup setting ([design](tone-sweeps.md)).
- **Renormalizing conversion matrices** to the reference impedances; they
  are referred to each port's own wave impedance today. It needs a sweep
  whose tones are commensurate with f_m (see [tone sweeps](tone-sweeps.md)),
  so it comes as a post-processing request later.
- **Energy spectra per frequency**: done (2026-12-16), as each port
  wave's energy spectral density in [port signals](port-signals.md).
- **Time-varying dispersion terms**: done (2026-12-16); every term field
  may vary in time and space ([design](time-varying-dispersion.md)).

## 4. Fields

- More monitor quantities: power loss density, electric and magnetic
  energy density: done (2026-12-16), see
  [monitor quantities](monitor-quantities.md). Surface current and charge
  on conductors: done (2026-12-18) in 2D and 3D
  ([design](surface-currents.md)); in 1D it is the H beside the
  conductor, which H monitors show already.
- **Voltage and current monitors** (E along a path, H around a loop), in
  2D and 3D: built (2026-12-19, [design](voltage-current-monitors.md))
  in both FDTDs, the outputs form, the 2D canvas and the 3D view.
- **Port line impedance**: built (2026-12-19): a voltage path, current
  loop or both on each mode of a 2D or 3D waveguide port give its line
  impedance over frequency, S referred to it or renormalized to
  `reference_impedance`, TDR in ohms; the port form, the canvases, the
  survey and the S view show them ([design](port-line-impedance.md)).
- **Compressed recordings**: done (2026-12-18): field monitors packed per
  frame (f32 by default, a *precision* per monitor), byte-shuffled and
  compressed with zstd as they record, served as f64; time monitors keep
  1 GB packed instead of 800 MB raw ([design](recording-compression.md)).
  Snapshots go to disk as the run goes (2026-12-18), so in a job service a
  recording is bounded by the disk rather than memory.
- **3D field views**: cutting planes in a 3D view, dB scales, peak and
  RMS, VTK export and arrows (in the volume or on the planes) are done
  (2026-12-18), then isosurfaces, field lines, isolines and the field
  along a line. Surface currents and charge on metals are recorded in
  3D and 2D and shown in the GUI (2026-12-18,
  [design](surface-currents.md)). The rest are candidates in
  [3D field views](field-views-3d.md).

## 5. Project model

- **Excitations**: elliptical polarization
  ([design](two-polarizations.md)), current densities
  ([design](current-densities.md)) and imported fields
  ([design](field-sources.md)) are done, and in 2D and 3D plane waves at
  any angle, ports on a region of a face, and modes from a mode solver.
- **Materials**: tabulated dispersion data
  ([design](dispersion-tables.md)), diagonal anisotropy
  ([design](anisotropic-materials.md)), lossy metal
  ([design](lossy-metal.md)) and instantaneous χ⁽²⁾ and χ⁽³⁾
  ([design](nonlinear-materials.md)) are done; a full tensor waits for 2D,
  dispersive Kerr and Raman responses can follow.
- **Touchstone blocks**: done for one-ports ([design](touchstone-blocks.md)),
  sharing the vector fitting of dispersion tables, and for 2 to 8 ports
  in 3D ([design](multiport-blocks.md); done 2026-12-24). 2D's in-plane
  elements can take multiport blocks with a use.
  - **A result as a block** (asked 2026-12-23): a job's S-parameters
    exported so that another project imports them as a multiport lumped
    element in one step: the Touchstone data with each port's reference
    impedance, name and order, the frequencies it is valid over, and
    whether it is passive and causal enough to fit. Needs multiport
    blocks first. Done 2026-12-24 ([design](result-blocks.md)): Touchstone
    2.0 with our comments as the format, mixed-mode files read back to
    single-ended, a read-and-check request on the editor that keeps the
    terminals asked for, and *Use as a block…* in the S-parameters view.
    Later: modal blocks that couple through a waveguide port's modes.
- **Circuits**: done for one pin ([design](circuits.md)): a netlist of
  our own solved by modified nodal analysis inside the field's step, from
  its DC operating point. Multipin circuits, with ports on element
  terminals, come with 2D; a SPICE importer can map onto the netlist.
- **Geometry**: 2D shapes done (box, polygon, circle, ellipse, ring and
  arc, with rotation), and overlaps resolve by the list's order
  ([design](project-2d.md)); 3D solids, booleans and imported boards and
  meshes done with the [geometry tree](geometry-tree.md).
- **Units**: done, as a rescale action that rewrites every field to keep its
  value ([design](units-rescale.md)).
- **Colors**: done, as property variables in color expressions (`$eps_r`,
  `$sigma`), see [materials](../project/materials.md#preview-color).
- **Save as**: done. Saves an open project under a new name and folder
  as a project of its own, which the GUI goes on in; the original keeps
  its last saved state ([files](../files.md#folders)).

## 6. Solvers and jobs

- **Solving excitations together**: done in the 1D FDTD, as a setup
  option with an amplitude and a delay per drive
  ([design](simultaneous.md)), with active S-parameters and F-parameters,
  and as a linear combination of a finished job's runs.
- **Voltage and current sources**: done in the 1D FDTD, as excitations of
  their own ([design](sources.md)). Solved together with a port they model
  a bias network in the field.
- **Sparser Fourier transforms**: done in the 1D FDTD, as a setting that
  samples every step, every n steps or as often as the run's highest
  frequency needs ([design](sparse-transforms.md)).
- **Meshers**: done, described like solvers with settings and
  capabilities, and a mesh a client asks for with a job spec, without
  running ([design](meshers.md)).
- **Capabilities per solver**: done; each solver's own card on the
  Solvers page lists what it supports, instead of one table with a column
  per solver, since solvers will be separate programs reporting their own.
- **Remote workers**: done; an `odezva-worker` binary runs a job spec from
  stdin and writes JSON lines, and the job service hosts a worker
  command's solvers with `--remote`, such as over SSH ([design](workers.md)).
- **A frequency-domain solver**: done in 1D, `fdfd_1d`, on the FDTD's
  grid with each cell's exact stencil, so layered structures come out
  exactly ([design](fdfd-1d.md)).
- **Solver programs**: done; each solver is a program of its own, run per
  job over stdio, writing its arrays straight into the job's directory, and
  the job service links no solver ([design](solver-binaries.md)).
- **Several job services**: done; the GUI runs each job on the least busy
  of several machines' job services, or on one picked by hand, each
  reporting its queue and its machine's load
  ([design](job-services.md)).
- **2D project model**: done; projects in the x–z plane with x faces, 2D
  shapes and the list's order for overlaps ([design](project-2d.md)).
  Elements, discrete ports and sources are edges in 2D
  ([design](fdtd-2d-elements.md)); current densities and field sources
  stay 1D.
- **2D and 3D** time-domain solvers: the 2D FDTD is designed
  ([design](fdtd-2d.md)), in five phases. Phase 1 is done: constant
  materials averaged over each cell, PEC, all four boundaries, CPML, plane
  waves at any in-plane angle, probes and monitors, and the mesh on the 2D
  canvas ([solver](../solvers/fdtd-2d.md)). Phase 2 is done: materials as
  1D takes them ([design](fdtd-2d-materials.md)), with conformal perfect
  conductors and lossy metal ([design](fdtd-2d-conductors.md)). Phase 4 is
  done: waveguide ports with a mode solver ([design](fdtd-2d-ports.md)),
  and the energy balance ([design](fdtd-2d-energy-balance.md)). Phase 3
  is done: Bloch-periodic cells for oblique plane waves
  ([design](fdtd-2d-bloch.md)). Phase 5 is done: lumped elements,
  diodes, Touchstone blocks, circuits, discrete ports and sources on edges
  ([design](fdtd-2d-elements.md)). The 2D FDTD is complete, voltage and
  current monitors included. The 3D FDTD is designed ([design](fdtd-3d.md)), in
  five phases; phases 1 and 2 are done: materials as in 2D, conductors
  and lossy metals with conformal walls, every boundary, plane waves at
  any angle, probes and monitors; phase 3 is done: waveguide ports with
  S-parameters ([design](fdtd-3d-ports.md)), port signals and the energy
  balance ([solver](../solvers/fdtd-3d.md)); phase 4 is done: elements,
  discrete ports and sources on paths of edges; phase 5 is done:
  Bloch-periodic cells for oblique plane waves. 3D projects take solids, six faces
  and rotations about any axis ([design](project-3d.md)); the GUI shows
  them in a three.js view and edits them in forms.
- **Preempting jobs**: to do. A project sent to a job service as a
  *preempting* job pauses the job the service is running, saves its state and puts it back at the
  head of the queue, then runs at once; the paused job resumes from where
  it stopped once nothing preempting is left. Today's priorities only
  order the queue. It needs each solver to save and restore a run's state
  (fields, transforms and recorded signals) at a step, which also lets a
  job survive a restart of its service. Anyone may send one for now;
  once services have users and API keys, a permission limits who may.

## 7. After the 3D FDTD

- **A bug-finding pass** over the whole program, services, solvers and
  GUI: done (2026-12-18); 23 bugs fixed, and the editor no longer gives
  a deleted entity's id to another. Open: whether the 1D FDFD should solve
  0 Hz as a DC limit rather than refuse it.
- **The new project form**: done (2026-12-18); its frequency range has a
  heading of its own, and its fields line up with the units above.
- **Project organization**: done (2026-12-18); saved projects sit in
  folders, which are directories of the projects directory, and the list
  shows when each was created and last saved, sorted by either
  ([project files](../files.md#folders)).
- **Geometry tree**: done (2026-12-19, [design](geometry-tree.md)):
  one tree of nodes with booleans, more shapes, bevels of named edges,
  sheets for thin copper, KiCad boards imported with their stackup and
  nets, anchors that put ports and loads on the geometry, symmetry
  nodes and thin wires; a tree rather than a timeline, for people and
  agents alike. Phase 1 done (2026-12-19): one id space for groups,
  objects and booleans, paths, batch edits with dry runs, the point
  query, booleans in the 2D and 3D FDTD, and the GUI's tree with booleans
  drawn in 2D and 3D. Phase 2 done (2026-12-19): anchors on
  named features, elements, excitations and outputs in nodes, and gaps
  between flat faces. Phase 3a done (2026-12-19): profiles with arcs
  through points, holes and corner fillets and chamfers, the `path`
  shape, and tapered extrusions, in 2D and 3D. Phase 3b done
  (2026-12-19): cones, tori, revolves, and fillets and chamfers on any
  box edges with blended corners. Phase 4a done (2026-12-19): array,
  mirror, polar and symmetric nodes that copy their contents and
  elements, and the model's list of them. Phase 4b done (2026-12-19):
  `$i`, `$j`, `$k` and `$n` grade copies and their loads. Phase 4c done
  (2026-12-19): excitations (on request) and outputs copy, with
  terminals, drives and results by copy. Phase 5 done (2026-12-19):
  sheets (opaque, or resistive by σ·t) in the 2D and 3D FDTD, and thin
  wires in the 3D FDTD, CPU and GPU. Phase 6 done (2026-12-19): KiCad
  boards imported into the project with their stackup, copper, plated
  holes, layers and nets to leave out, pads as anchors, components as
  lumped elements, and re-import. Phase 7 done (2026-12-19): STL meshes,
  kept in the project, closed ones filling their material alone or in
  booleans. Phase 8 done (2026-12-19): fillets and chamfers of the edges
  a boolean makes, named by the two operand faces that meet there,
  computed in the point test without a geometry kernel.
- **Geometry tags**: done (2026-12-20); nodes carry free tags, a
  group's covering what is in it, and boards' content `layer:` and
  `net:` tags; setups leave tags out, a tag is enabled or disabled at
  once, and the geometry is listed by tag
  ([design](geometry-tree.md#tags)).
- **Split jobs**: done (2026-12-20, [design](split-jobs.md)): one
  job's runs split into parts on several job services, a group job on
  one of them following the parts and joining their results; small
  results are joined and large ones stay where they were made, and a job
  splits only when asked. Since the same day also by band, each part a
  slice of the frequency points, so that a Bloch-periodic cell holds its
  angle per slice ([design](split-jobs.md#band-parts)).
- **Parameter sweeps**: done (2026-12-20,
  [design](parameter-sweeps.md)): a project's sweeps name a setup and
  the parameters' values, as lists or linear ranges, every combination
  or together; a sweep job runs each point as a job on the services'
  workers and tags every result with its point. Logarithmic ranges and
  a plot of every point against one parameter done (2026-12-20), and
  each point split by runs or band, and MDIF export (2026-12-20).
- **Optimization**: done (2026-12-20, [design](optimization.md),
  [usage](../project/sweeps-optimizations.md)): goals measured on the
  job service, a study recording every evaluation, and one
  ask-and-tell loop driven by a built-in algorithm (Nelder–Mead,
  CMA-ES), by a client's own, or assisted, each batch approved before
  it runs; the GUI and MCP drive it. Network goals refer S to complex
  loads as power waves, for conjugate matches such as RFID chips.
- **Waveguide ports for tilted lines**: done (2026-12-20); a 3D port
  takes a `direction` up to 60° off its face's normal, solves its modes
  across the line and launches and measures them along it
  ([design](tilted-ports.md)). A port on a plane tilted off the axes,
  staircased with a delay per cell, would cost about as much as the
  waveguide port itself, and waits until a project needs it.
- **MCP service**: done (2026-12-20, [design](mcp-service.md)):
  `odezva-mcp`, a client beside the GUI whose tools are generated from
  the services' OpenAPI documents, so that a new endpoint is a tool with
  no MCP work, and a test catches one that can't be. Phase 1 done
  (2026-12-20): the tools over stdio, errors as tool errors, and the
  coverage test ([usage](../mcp.md)). Phase 2 done (2026-12-20):
  `run_setup`, `jobs_wait` with progress, links for large answers, the
  resources, and several job services. Toolsets done (2026-12-20): a
  tool's toolset is its operation's tag, by the module that routes it.
- **FIT with subgridding**: an experiment (2026-12-20,
  [design](fit-subgridding.md)): CST's time-domain technique with nested
  boxes of finer cells and local time steps, on a sparse FIT core. It
  paid only for a small feature in a large domain (1.4× there) and lost
  to the 3D FDTD elsewhere; subgridded blocks inside the 3D FDTD wait
  until projects need them.
- **Mesh cache**: not needed (2026-12-20). It would have stored a mesh
  per geometry and mesher settings, but the 3D setup takes about 0.2 s
  for 2.5 M points, and the GPU opens while the grid is built.

## 8. Later, with 2D and 3D

- **AI synthesis of EM structures**, to explore: models trained on the
  solvers' own runs that propose powerful, novel structures from a
  specification (inverse design by generative models, neural
  surrogates, reinforcement learning), beyond tuning a given
  geometry's parameters ([goals and algorithms](optimization-goals.md)).
- **Job service analytics**: statistics of a job service's use and its
  users, such as jobs, hours and queue waits per user and project; for
  that, clients identified reliably, perhaps by gateway keys and
  authorization in place of trusting what a client says it is.
- **Discrete values in optimizations**: parameters that take only the
  values of a list the user gives, such as a standard series of
  resistors, beside continuous ones, and an algorithm for such mixed
  problems, so an optimum lands on parts that can be bought.
- **Far field**, beyond its first step ([design](far-fields.md)): axial
  ratio and polarization bases, side lobes, far fields of combined runs
  and of periodic structures.
- **Mixed-mode S-parameters**, with multi-conductor ports: S_dd, S_cc
  and S_cd for port pairs you name, a view and export of the same S;
  reading mixed-mode files is done with [result blocks](result-blocks.md).
- **Behavioral elements**, only if users need them: one element type
  whose current and charge are expressions of its voltage (`$v`), like
  SPICE's B sources. It alone would need voltage-dependent expressions:
  staged evaluation inside Newton, derivatives by dual numbers, and
  convergence that depends on what the user writes.
- **SPICE co-simulation** through ngspice's shared library, for
  transistor models and model libraries.
- **SAR**, thermal coupling, equivalent circuits from S-parameters, eye
  diagrams.
- **Symmetries**, beyond CST's mirror planes: stated by the
  [geometry tree](geometry-tree.md#symmetry)'s symmetry nodes (built) or
  detected from the structure, run by superposition of even and odd parts so that any
  excitation runs reduced, quarter and half turns, glide and screw
  symmetry, space–time symmetry of traveling-wave modulations, and
  bodies of revolution as a 2D solver of their own
  ([2D FDTD](fdtd-2d.md#symmetries-later)). The 3D FDTD detects mirror
  planes on its grid and steps half, a quarter or an eighth of it for
  runs driven on them or by waveguide modes the planes cut, and steps
  mirrored discrete ports' runs together as even and odd parts, on the
  CPU and the GPU (built); mirrored waveguide port pairs, plane waves
  and the energy balance in half runs are next
  ([Mirror planes in the 3D FDTD](fdtd-3d-symmetry.md)).
- **Arrays**: lattices of a repeated group with index variables (`$i`,
  `$j`) in its expressions are built, as the geometry tree's array nodes,
  solved whole. Still to come for graded and space–time-coded
  metasurfaces and phased arrays: solving them as a unit cell, by
  element factor × array factor or by the array scanning method
  ([design](arrays.md)).
- **Adaptive mesh refinement** and convergence curves.
- **Help from the book** (asked 2026-12-21): the GUI's explanation
  texts, the paragraphs under form sections and long tooltips, become
  links into this book, which the GUI serves and shows itself, so that
  each thing is explained once and stays current.
- **Viewport renderers** (asked 2026-12-21): saved in the project, each
  a prepared view (what is shown: section, geometry, mesh plane, fields
  or results, the camera with its projection, the toggles) with an
  image's resolution and format, which takes a picture of that view.
  Anyone who opens the project can run one, or all of them in one go,
  from the GUI or through the API, for reports and for agents.
- **A board's RF parts** (asked 2026-12-24): so that a matching network
  or anything else on a board's RF path comes in with the board and
  counts in the simulation. In this order:
  1. Component values as `pcb_` parameters (`pcb_c1`, `pcb_l2`)
     ([design](board-rf-parts.md); done 2026-12-24), a box
     in the import dialog like the stackup's, so sweeps and the
     optimizer can retune a match; each part's choices (model, file,
     value) kept by reference across re-imports.
  2. Real parts from their makers' S-parameter files
     ([design](board-part-models.md); done 2026-12-24): a project
     library of makers' Touchstone files by part number, the part
     number from the footprint's `MPN` field or typed in the GUI. A
     two-pad part measured in series or in shunt becomes its impedance
     between its pads, a one-port Touchstone block. A part without a
     model falls back to its ideal value, with a warning that lists
     every such part; a model short of the band is warned of too.
     Tuning a part with a model picks among part numbers, which needs
     an optimizer over discrete values, such as a user-defined resistor
     series.
  3. Diodes (ESD protection, varactors, PIN switches) from `Sim.Device`
     D and its parameters, onto the SPICE level-1 diode element
     ([design](board-diodes.md); done 2026-12-24).
  4. Parts of more than two pads (baluns, filters, RF switches) with
     multiport blocks, their pads and reference given on the part model,
     and named states for switches ([design](multiport-blocks.md); done
     2026-12-24). Chip antennas stay geometry.
- **Reusable geometry components** (asked 2026-12-23): a piece of
  geometry defined once, with parameters of its own, and placed many
  times in a project or across projects, each placement giving its own
  values; editing the definition updates every placement.
- **HF PCB editor** (asked 2026-12-23): a geometry editor for the RF
  part of a board: transmission lines, lumped elements on footprints to
  choose from, and copper areas with KiCad's fill modes, simulated here
  and exported to KiCad as a component. Open: whether it makes a PCB
  node of its own, drawn in a 3D editor built into the GUI.
  Accepted 2026-12-24 ([proposal](hf-pcb-editor.md)): a board node
  without a file, its layers, nets, copper, zones, vias and parts drawn
  here, widths from impedance functions, a 2D layout view, and a
  `.kicad_mod` of custom pads per net.
- **GPU acceleration** for 2D and 3D: done. Proposed as one solver program per
  kind of acceleration, `fdtd_3d_gpu` beside `fdtd_3d`
  ([design](acceleration.md)); `fdtd_2d_gpu` is built
  ([design](fdtd-2d-gpu.md)), and `fdtd_3d_gpu` for all the 3D FDTD
  takes (lossy metal, elements, discrete ports, sources, diodes,
  circuits and Bloch-periodic runs since 2026-12-20; diodes and circuits
  solved on the CPU between steps)
  ([solver](../solvers/fdtd-3d-gpu.md)), with two batches in flight and
  fused dispatches. The project, job specs, results and the solver
  protocol stayed as they were, the 3D FDTD keeps its fields as flat
  arrays per component for the kernels, and each worker of a job service
  can be given a GPU of its own (`--gpus`,
  [Choosing a GPU](../services.md#choosing-a-gpu)). Still to come:
  `/api/status` reporting the machine's GPUs and their memory, and the
  automatic pick preferring a service with a free GPU when a setup asks
  for one.
- **Formal verification with Lean** (asked 2026-12-26): a pass over the
  code to choose the parts worth proving in Lean, such as the stability
  of the subgrid coupling and its local time steps, the energy balance
  of the update, and the expression evaluator.
- **Reload a board in one click** (asked 2026-12-26): the board's tree
  row re-imports it, but through the file picker, since the browser
  gives the editor a file's content and name, not its path. Keeping the
  file's handle (the File System Access API, in Chromium browsers only)
  would let the row read the same file again without asking.
