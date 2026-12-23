# Change Log
All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](http://keepachangelog.com/)
and this project adheres to [Semantic Versioning](http://semver.org/).

## [Unreleased]
### Added
 - job priorities, and job services that start a queued job only when its CPU cores, GPU and memory are free, showing its place in the queue and what it waits for
 - a design proposal for compressing recordings
 - a 3D view of 3D field monitors, with cutting planes normal to each axis inside the volume and its objects
 - folders for saved projects, and each project's creation and last-saved dates, sortable in the list
 - a single-precision setting for the 3D FDTD on the CPU, about 1.6x faster on large grids
 - extrapolated energy-decay stops in the 3D FDTD, on the CPU and the GPU
 - far-field outputs in 2D and 3D: patterns, directivity, gain, realized gain and radar cross section, with a 3D pattern view and polar cuts
 - 3D Bloch-periodic cells for plane waves crossing periodic faces at an angle
 - 3D lumped elements, diodes, Touchstone blocks, circuits, discrete ports and voltage and current sources on paths of grid edges
 - the setup form surveys 3D ports' modes, with a map of each mode's E across its plane
 - 3D field monitors show on a cutting plane normal to x, y or z, with the objects' section drawn over them
 - phases for simultaneous drives, at a phase frequency
 - the energy balance and port signals in the 3D FDTD
 - waveguide ports with S-parameters in the 3D FDTD, on the CPU and the GPU
 - conformal walls, lossy metal and GPU dispersive, nonlinear and time-varying materials in the 3D FDTD; runs whose fields diverge now fail
 - Output, element, port and source forms edit x and z in 2D and x, y and z in 3D
 - 3D FDTD steps materials that vary in space and time, dispersive and nonlinear materials
 - a 3D view of 3D projects (three.js), with 3D shape and transform forms
 - job warnings name time monitors that their 800 MB cap cut short or that kept over 1 GB
 - `scripts/dev.sh --release` runs optimized builds of the services and solvers
 - a 3D FDTD solver that steps its fields on a GPU (`fdtd_3d_gpu`), 6–9 times faster on large runs
 - 3D projects with solids, six faces and rotations about any axis, and a 3D FDTD solver (`fdtd_3d`, phase 1: constant materials, perfect conductors, plane waves at any angle, probes and monitors)
 - a 2D FDTD solver that steps its fields on a GPU (`fdtd_2d_gpu`), 4–6 times faster on large runs
 - Roadmap items after the 3D FDTD: a bug-finding pass, the new project form, project organization and geometry tags
 - Time monitors snap to whole time steps, take power at one instant, default to an automatic step, are estimated in the mesh preview, and play smoothly between frames
 - Warnings about energy left in the domain when an FDTD run ends, shown on the Results page, and a max_time setting for the energy-decay stop
 - A design proposal for accelerated solvers, a GPU 3D FDTD beside the plain one
 - Lumped elements, diodes, Touchstone blocks, circuits, discrete ports and sources on edges in the 2D FDTD
 - Bloch-periodic cells in the 2D FDTD for plane waves crossing periodic faces at an angle
 - conformal perfect conductors and lossy metal in the 2D FDTD
 - 2D port tests: a step between slab widths, reference planes, a Bragg mirror and a ring resonator
 - 2D FDTD energy balance with cross sections, port signals and extrapolation
 - Color maps for 2D field plots: CST's Rainbow (the default), Fire and Inspire, Viridis, Magma, Inferno, Plasma, Cividis, Turbo, Gray, Blue–white–red and Cool–warm, chosen apart for signed values and magnitudes
 - Waveguide ports in the 2D FDTD, with mode solving, regions, S-parameters and a port modes view
 - setups that leave out objects, groups, elements, excitations or outputs, so one project holds several variants
 - The 2D FDTD takes materials that vary in space and time, dispersion, loss tangents, tables, diagonal anisotropy and χ⁽²⁾/χ⁽³⁾ nonlinearity, with a materials diagnostic; its loops share a thread pool and pick their thread count by grid size
 - a frames-per-period setting for the phase player
 - a phase player that plays 2D frequency maps through one period
 - 2D field results as x–z maps, played over time for time monitors, with the structure drawn over them at a chosen opacity
 - a 2D FDTD solver (phase 1): graded rectilinear mesh with averaged materials, PEC, all four boundaries with CPML, plane waves at any in-plane angle, probes and monitors; the 2D canvas draws the mesh
 - The 1D geometry view draws the mesh a setup's mesher makes, with the PMLs and each cell's resolution, to tune it before running.
 - Arrow keys nudge the selected geometry by grid steps, Shift by larger ones.
 - Ctrl snaps the scale handles and the rotate knob to other objects and the grid.
 - Snapping moves to other objects' corners and edges on Ctrl, with buttons for grid and object snapping
 - Configurable 2D canvas grid: spacing, minor lines, show and snap per project
 - Geometry tree: objects and groups with transforms (translate, rotate, scale about a pivot); 2D canvas workspace with move, rotate and scale gizmos; polygon points pasted and copied as text
 - 2D projects in the x–z plane with x faces, box, polygon, circle, ellipse and ring shapes with rotation, priority overlaps and a 2D geometry view
 - Several job services: each reports its load at /api/status, --runtime is repeatable in the app, and runs go to the least busy service or one picked by hand
 - a 1D frequency-domain solver, fdfd_1d, exact for layered structures
 - remote workers, an odezva-worker binary the job service runs with --remote
 - meshers described like solvers, with a mesh preview before running
 - sparse Fourier sampling in the 1D FDTD, every n steps or automatic
 - Circuit elements, netlists of R, L, C, couplings, sources, controlled sources and diodes solved with the field
 - Touchstone blocks, one-port S, Y or Z data fitted to a passive admittance sheet
 - dispersion tables, measured ε or μ fitted to passive poles by vector fitting
 - field sources that launch fields imported from another job or tool
 - current density excitations over a region, varying in space
 - instantaneous nonlinear materials (χ⁽²⁾ and Kerr χ⁽³⁾)
 - lossy metal materials, solved by their surface impedance
 - diagonal anisotropic materials (per-axis ε, μ, σ and σm), solved by the 1D FDTD along x and y
 - elliptical plane waves, and 1D runs with two polarizations so drives solved together may lie at any angle
 - property variables ($eps_r, $mu_r, $sigma, $sigma_m) in preview colors
 - a units rescale that rewrites every field to keep its value
 - electric and magnetic energy density and power loss density monitors
 - time- and space-varying dispersion terms
 - energy spectra per frequency of the port waves
 - tone sweeps, one run per frequency, for conversions wider than the modulation
 - material response plots, with each loss tangent fit beside its model and given values
 - early stop that extrapolates ringing signals from their fitted modes
 - resonance frequencies and Q factors fitted to stored time signals
 - TDR impedance profiles in port signals of ports driven with DC content
 - Touchstone export of S, Z and Y matrices, version 1 and 2.0
 - Z and Y matrices and S renormalized to other reference impedances, from a finished S-matrix
 - port signals output with incident and outgoing port waves over time and their absolute spectra
 - reference planes for waveguide ports
 - linear combination of a finished job's runs, as a job of its own
 - F-parameters of runs that drive excitations together
 - Active S-parameters and impedances of runs that drive excitations together
 - Solving excitations together in one run, each drive with an amplitude and a delay
 - Ideal voltage and current sources (voltage_source, current_source): excitations inside the domain without S-parameters, a short or open while idle, supported by the 1D FDTD and the GUI
 - A project unit for conductance
 - Diode temperature, shunt conductance and parallel capacitance, which together reproduce CST's diode
 - Project units for resistance, voltage, current, conductivity, magnetic conductivity and electric field
 - Diode bias, a DC current or voltage that sets the operating point runs solve around
 - Diode elements by the SPICE level-1 model, constant or varying in time, as arrays of diodes of a given pitch and direction in 1D; a diodes solver capability; voltage and current units; a diode editor in the GUI
 - Radiation and total efficiencies in the energy balances of port runs, per frequency and over the whole run, with a chart and totals in the GUI
 - Discrete ports: a source in series with its impedance (50 Ω by default) inside the domain, a sheet across it in 1D, with S-parameters referred to its impedance and mixing with waveguide ports in one S-matrix
 - A roadmap of what is left to build
 - Lumped elements: series or parallel RLC circuits at a point, sheets across the domain in 1D with values per square, optionally time-varying with $t; inductance and capacitance units; element rows and totals in energy balances; a lumped_elements solver capability; an Elements section and markers in the GUI
 - Complex views for result charts: magnitude in dB or linear, phase wrapped or unwrapped, real and imaginary parts, group delay, polar, and for S-parameters VSWR, impedance and a Smith chart; automatic or manual axis scaling
 - Conversion results for time-varying materials: absolute spectra over a band and conversion per order on probes, the conversion matrix of S-parameters, a modulation total in energy balances, a sidebands_overlap warning, and output_bands and conversion solver capabilities
 - Magnetic loss tangents on materials, tan δ of μ at one frequency, run as Debye terms like the electric ones
 - Loss tangents on materials: tan δ at one frequency, wideband by the Djordjevic–Sarkar model, run as Debye terms, with a loss_tangent solver capability
 - JSON Schema of the project file at GET /api/project-schema
 - Material preview colors as expressions in RGB, HSV, HSL or a color scale, optionally parametrized to vary with $t and $z; a sampled material map drawn behind the 1D geometry and field results, with a time slider
 - Energy balance output: where each run's power goes, to ports, out through open faces and into lossy materials, with the residual and the energies of the whole run.
 - A playback speed setting for field series
 - Model warnings, starting with signals whose band does not cover the frequencies of interest
 - Built-in pulse signals: Gaussian pulse, Ricker wavelet, tone burst and sine with ramps
 - Time monitors can record until the run stops
 - Output parameters shown in Results
 - Solver diagnostics
 - Monitor regions
 - Plane-wave angles
 - Port modes
 - Dimension-ready geometry
 - Disabled objects
 - User guide
 - Development script
 - Unsaved changes warning
 - Undo and redo
 - Port polarization
 - Job checks
 - Solver capabilities
 - Solver settings
 - Separate project editor and job service
 - Appearance settings
 - Results charts
 - Geometry editor
 - Web GUI
 - Results export
 - Field monitors
 - S-parameters
 - Varying materials
 - Dispersive materials
 - 1D FDTD solver
 - Worker pool
 - Jobs
 - Event stream
 - API endpoints
 - Model checking
 - Project files
 - Expression fields
 - Project model

### Changed
 - field maps interpolate between mesh nodes, with a toggle to show the cells
 - the GPU solvers keep two batches in flight and the 3D one fuses its dispatches, stepping faster
 - a deleted entity's id is never given to another, also after reopening the project
 - the roadmap notes the bug-finding pass and its open questions
 - the 3D FDTD sets up and steps faster: about 3x on the CPU and on the GPU for a 2.5M-point grid
 - time monitors take a snapshot every Nth time step, automatic or set, instead of at a step in seconds, and their playback shows the spacing
 - 2D field views fit the results pane: the heading and controls share one row and the map sizes to the space left, player included
 - Where objects overlap, the later entry of the geometry list wins and is drawn in front, replacing the per-object priority; drag rows, Alt+Up/Down or the order buttons reorder the list.
 - solver and mesher cards on the Solvers page start collapsed
 - every solver is a program of its own, run per job over stdio, writing its arrays into the job directory
 - the Solvers page shows each solver's capabilities on its own card
 - Diode parameters show their symbols with subscripts
 - Refused element updates name the field with its circuit. or position. prefix
 - Face ports are now waveguide ports (waveguide_port); projects and requests with port still load
 - A loss tangent fit names its value at infinite frequency infinite instead of epsilon_inf
 - Parameters are a tab of the bottom panel, editable from any section; projects open on Geometry
 - The geometry view is free, with Reset view instead of the range menu, and pans by dragging
 - Projects open with their model built
 - Every API error is JSON with a machine-readable code; refused runs are not_runnable with their issues
 - Material color is now preview_color; American spelling throughout
 - Solvers record outputs through one shared recording layer; the test solver now records a traveling wave instead of made-up results.
 - Objects are now the geometry, and the frequency range the frequencies of interest, in the API, project files and GUI
 - Field results give a grid instead of positions
 - Dev script runs the test solvers
 - Results are per terminal
 - Design docs moved into the book
 - Shapes are boxes and positions are points
 - Setups name their solver

### Removed
 - the test solvers, their odezva-test-solver program and the --test-solver options
 - API test crate

### Fixed
 - the 3D view redraws on material and port edits, rejected expressions keep their text, and stale answers no longer overwrite newer ones in the GUI
 - absurd ids no longer crash a service, unit changes are all or nothing, extrapolated energy balances add up, the 2D GPU solver refuses grids it cannot hold, and the 1D FDFD refuses 0 Hz
 - 3D jobs can be cancelled, saves are atomic, large projects are accepted, and a failed solver start or unreadable saved project is reported
 - the new project form's frequency fields line up with the fields above
 - smooth playback of field series stepping back, projects saved with a time monitor's step failing to open, and GPU solvers not finding the GPU on WSL
 - 3D waveguide ports over a guide's opening inside metal walls, which were refused or launched too little power, and the 3D view drawing a port over its whole face
 - job progress showed "energy NaN dB" before any field arrived
 - the 3D conformal walls lost energy and slowed TEM modes
 - the dev script showed no progress while building the services
 - a staircased coaxial line in the 3D FDTD had no TEM mode
 - a monitor region or probe on the domain's edge is no longer refused as outside it when its expression rounds a hair past the edge
 - a plane wave with E along an electric wall it travels beside (or H along a magnetic one) is refused instead of giving wrong fields
 - large field monitors load in moments: datasets are sent uncompressed and series load a few frames at a time
 - fields between metal walls with open ends no longer grow without end in the 2D and 3D FDTD
 - the domain's faces no longer overflow the panel beside the canvas
 - S-parameters of ports with reference planes no longer crash the solver when saved
 - The editor no longer opens a sample project at start
 - The leftover-energy warning says how far the energy fell below its peak, not "0.0 dB of its peak energy"
 - The 2D FDTD's fill fractions at objects' faces on a graded mesh: each half of a node's dual cell is sampled on its own
 - the 2D mesh preview of a project with a perfect conductor
 - expanding a solver card no longer shifts the page sideways
 - a second scrollbar on the Solvers page
 - Jobs no longer show as outdated after their project is saved and reopened unchanged.
 - Field series playback no longer shifts the layout as the time label changes
 - Time monitors with a region are checked for ending before they start

## [0.0.3] - 2026-12-23
### Fixed
 - the license notice names the project at https://github.com/JustArri/Odezva

## [0.0.2] - 2026-12-23
### Added
 - a README with a short description, a word from the author and the license

## [0.0.1] - 2026-12-23
### Changed
 - licensed under the PolyForm Noncommercial License 1.0.0: free for noncommercial use only


[Unreleased]: https://github.com/JustArri/Odezva/compare/main...dev
[0.0.3]: https://github.com/JustArri/Odezva/compare/v0.0.2...v0.0.3
[0.0.2]: https://github.com/JustArri/Odezva/compare/v0.0.1...v0.0.2
[0.0.1]: https://github.com/JustArri/Odezva/compare/v0.0.0...v0.0.1
