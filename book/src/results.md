# Results

Results are physical and solver-agnostic: what the outputs asked for, in SI
units, whichever solver made them.

```
Results { job, outputs: [OutputResult], diagnostics, warnings? }
OutputResult { output, name, copy?, terminal, data }

data (tagged by `type`)
├── time_signal      a probe in a time-domain run, with its spectrum
├── spectrum         a probe in a frequency-domain run
├── field_snapshot   a frequency monitor
├── field_series     a time monitor
├── s_matrix         S-parameters: terminals, reference_impedances, frequencies, values
├── active_s_parameters  of a joint run: F-parameters, and active S-parameters and impedances
├── energy_balance   where a run's power went, per frequency, and its energies
├── port_signals     port modes' waves over time and their absolute spectra
└── far_field        a pattern over directions at one frequency
```

Probes, monitors, energy balances, port signals and far fields have one result per terminal, with `terminal` set to the
one solved, `{ excitation, mode }` (mode 0 for a plane wave), with `copy`
for a copy of an excitation in a copy node; S-parameters have one result
for the whole run (`terminal` is null). An output in a copy node has a
result for each copy, named by it (`probe[2]`) and with its number in
`copy`, absent for copy 0.

| Type | Contents |
|---|---|
| `TimeSignal` | `start`, `step`, `values` (real, evenly sampled), and a `spectrum`; with a band, `band` (the absolute spectrum, datasets `band_frequencies`, `band_spectrum`); with a conversion, `conversion` |
| `Spectrum` | `frequencies`, `values` (complex) |
| `FieldSnapshot` | `frequency`, a `grid`, components `x`, `y`, `z` (complex phasors, the grid's shape) |
| `FieldSeries` | `times`, a `grid`, components `x`, `y`, `z` (real, `[times, …the grid's shape]`) |
| `ScalarSnapshot` | `frequency`, a `grid`, `values` (the grid's shape): real for an energy or loss density averaged over a period, complex for a phasor such as the surface charge |
| `ScalarSeries` | `times`, a `grid`, `values` (real, `[times, …the grid's shape]`) |
| `SMatrix` | `terminals`, `reference_impedances` (Ω), `frequencies`, `values` (complex, `[frequency, i, j]`: S_ij with terminal j excited); `wave_impedances` (Ω, each port's own, which a conversion is referred to); `reference_phases` (rad, `[frequency, terminal]`: the phase a wave gains from its port to its reference plane, negative for a plane inside); `cutoff_frequencies` (Hz, per terminal, absent when none cut off: below it the terminal's S-parameters are 0); `line_impedances` (Ω, `[frequency, terminal]`, present when a waveguide port's mode has a voltage path or current loop: NaN for other terminals and where unknown); `reference_impedance_spectrum` (Ω, `[frequency, terminal]`, present when a terminal's reference follows its line: `reference_impedances` then holds its value at the mode frequency); with a conversion, `conversion` |
| `ActiveSParameters` | `terminals` (the listed port modes), `reference_impedances` (Ω), `frequencies`; the F-parameters `incident` and `outgoing` (complex, √(W/m²) in 1D, `[frequency, terminal]`: aᵢ and bᵢ over the reference signal); `driven` (indices into `terminals`), and their `values` (complex, `[frequency, driven]`: Sᵢ = bᵢ/aᵢ) and `impedances` (complex, Ω, `[frequency, driven]`) |
| `PortSignals` | `terminals` (the listed port modes), `reference_impedances` (Ω), `start` and `step` (s); `incident` and `outgoing` (real, √(W/m²) in 1D, `[time, terminal]`); `frequencies` (the band) and `incident_spectrum` and `outgoing_spectrum` (complex, √(W/m²)·s, `[frequency, terminal]`, not divided by any signal); `incident_energy` and `outgoing_energy` (real, J/(m²·Hz) in 1D, `[frequency, terminal]`: the energy spectral density 2\|X(f)\|², whose integral over f ≥ 0 is the wave's energy); when a listed port is driven with DC content, `tdr_impedance` (real, Ω, `[time, terminal]`: the [TDR](design/tdr.md) profile, NaN for other ports and before the step rises) |
| `FarField` | `frequency` (Hz); `theta` and `phi` (rad: θ 0 to π and φ 0 to 2π in 3D, θ 0 to 2π around the x–z plane and φ `[0]` in 2D); `e_theta` and `e_phi` (complex, `[theta, phi]`: r E in V, √ρ E in V/√m in 2D, without e^{−jkr}); `directivity`; with ports or sources `gain` and `accepted_power`, with ports `realized_gain` and `stimulated_power`, with one plane wave `rcs` (m², m in 2D); `radiated_power` (W, W/m in 2D) |
| `ConversionData` | `modulation_frequency` (Hz), `orders` (real, `[order]`), `frequencies` (the input frequencies) and `values` (complex, `[order, frequency]` for a probe, `[order, frequency, i, j]` for S-parameters); datasets `conversion_orders`, `conversion_frequencies`, `conversion` |
| `EnergyBalance` | `frequencies`; `incident` and `residual` (`[frequency]`); `ports` (`[port mode, frequency]`, rows named by `port_terminals`), `faces` (`[face, frequency]`, by `face_names`) and `materials` (`[material, frequency]`, by `material_ids`, each `{ id, name }`), all real, W/m² in 1D, W/m in 2D, W in 3D; in runs a port drives `radiation_efficiency` and `total_efficiency` (`[frequency]`, fractions); in time-domain runs `totals`: `injected`, `ports`, `radiated`, `absorbed`, `stored`, `modulation`, `residual` in `unit` (J/m² in 1D), and in port runs `radiation_efficiency` and `total_efficiency` |

- Spectra, monitor phasors, S-parameters and energy balances are **divided by the
  excitation signal's spectrum**, so they describe the structure, not the
  pulse.
- Phasors follow x(t) = Re(X e^{jωt}).
- `warnings` names what a job left out and why, such as the outputs a
  [combination](jobs.md#combining-runs) cannot form, a run that ended
  with energy left in the domain, so that its spectra are of a truncated
  signal, what an [extrapolated](design/extrapolation.md)
  run could not complete, or an S-parameter that jumps at one frequency.
  That is a resonance narrower than the frequency step: the point leaves
  the middle of its neighbors by more than 0.1 and by more than their own
  difference, which a resolved resonance, its points walking round its
  circle, never does. The warning names the entry, the frequency and the
  step, such as *'S': S21 jumps at 2 GHz, a resonance narrower than the
  50 MHz step; add frequency points around it to resolve it*. The job
  service checks every S-matrix it stores, of any solver.
- S-parameters are over the project's frequencies of interest, sampled by the
  setup's frequency points.

## Field grids

Field snapshots and series give every component on one grid, in meters:

```
grid
├── rectilinear { x?, y?, z?,     coordinates along each axis the project has
│                 materials? }   the material id of each point, from solvers that tell
├── points { positions }         [points, axes], for solvers without a structured mesh
└── surface { vertices,          [vertices, 3], m
              cells,             [cells, 3] ([cells, 2] in 2D), vertex indices, real
              normals,           [cells, 3], unit, out of the conductor
              areas,             [cells], m² (m in 2D)
              materials }        [cells], each cell's conductor
```

- On a **rectilinear** grid the values sit at every combination of the
  coordinates. Arrays index the axes in x, y, z order, skipping those the
  project does not have: a 1D snapshot is `[nz]`, a 3D one would be
  `[nx, ny, nz]`.
- A solver whose components sit at different places (FDTD staggers E and
  H) interpolates them to the one grid.
- `grid.materials`, of the grid's shape, gives the material each point's
  values belong to (the 2D and 3D FDTD give it): the field jumps between
  materials, so a reader should not interpolate across them. A point on a
  perfect conductor's surface belongs to the side outside it.
- A **surface** holds values per cell, a triangle's value at its
  centroid (in 2D, a piece of an outline's at its middle, its vertices at
  y = 0): `[cells]` for a scalar snapshot, `[times, cells]` for a
  series. A script integrates over it with the areas and normals alone:
  Σ J_s,z · area over a stretch of a wire, divided by its length, is the
  wire's current. Surface current and charge monitors give it.
- Grids are datasets too: `grid.z` (prefixed like the rest, `e0m0.grid.z`)
  or `grid.positions`.

## Datasets

Every array is a **dataset** with a shape, an SI unit and a type (`real` or
`complex`). Results per terminal are prefixed with the excitation's id and the mode:
`e0m0.values`, `e0m0.frequencies`, `e0m0.spectrum` for a probe in the run
of excitation 0's first mode, `e0c3m0.values` in the run of its copy 3;
S-parameters have plain `frequencies` and `values`. An output's copy
prefixes its own: `c2.e0m0.values` for copy 2 of a probe. In the
index, the arrays sit inside each result's `data`, each with its `dataset`
name, `shape`, `unit` and `dtype`.

| Request | Answer |
|---|---|
| `GET /api/jobs/{id}/results` | The index: every result with its datasets' names, shapes, units and types |
| `GET /api/jobs/{id}/results/{output_id}/{dataset}` | The array as JSON |
| the same with `Accept: application/x-npy` | The array as a NumPy `.npy` file, in f64 (a packed one unpacked) |
| the same with `?start=k&count=n` | Only frames k to k + n along the first axis, such as a few time steps of a field series |
| `GET /api/jobs/{id}/results/{output_id}/extent?datasets=x,y,z` | Each dataset's smallest and largest value and the 99th percentile of its \|value\| (`p99`), and the largest magnitude of the vector they form and its 99th percentile (`magnitude_p99`), without fetching them; the percentiles come from a histogram of 64 bins an octave, so they are good to about 1 % |

`.npy` files are sent uncompressed: f64 arrays barely compress, and
compressing a large one took far longer than sending it. Field monitors are
stored packed (see below) and unpacked as they are served.

As JSON, an array is `{ "shape": [...], "unit": "V/m", "dtype": "real",
"values": [...] }`; complex values are `{ "re": …, "im": … }`.

## Z and Y matrices, and renormalized S

An S-parameters output's S-matrix in other forms, computed when asked from
the stored one; nothing is stored or rerun:

| Request | Answer |
|---|---|
| `GET /api/jobs/{id}/results/{output_id}/network?parameters=z` | The impedance matrix, Ω |
| `…/network?parameters=y` | The admittance matrix, S |
| `…/network?parameters=s&reference_impedances=50,75` | The S-matrix renormalized to these impedances (Ω, comma-separated: one per terminal, or one for all) |
| `…/network?parameters=s&reference_impedances=15-133.8j` | Against complex impedances, such as a chip's: power waves (Kurokawa), so Sᵢᵢ = (Z − R*)/(Z + R) for one port, zero at the conjugate match, and 1 − \|S\|² the share of power the load takes |

Each is `[frequency, i, j]`, complex, over the S-matrix's frequencies and
referred to its reference planes; JSON by default, `.npy` with
`Accept: application/x-npy`. Entries of a singular matrix (Z of an ideal
open) are NaN, `null` in JSON; a network with no Y (a shunt element) or no
Z (a series one) gets large values dominated by the run's error. In 1D
impedances are per square.

- `not_found`: no such job or output, or the output has no S-matrix (a
  joint run's S-parameters are active S-parameters).
- `invalid_request`: `parameters` other than `s`, `z` or `y`; a count of
  impedances other than one or the terminals'; an impedance that is not
  a number with a positive real part (`50`, `15-133.8j`, `15 - j133.8`;
  `i` serves for `j`); or impedances with `z` or `y`, which do not depend
  on them.

`…/network?parameters=s` alone refers S to each port's
[load](project/excitations.md#a-ports-load) at each frequency, as power
waves, for ports with one; the rest keep their own impedance.

In the GUI, each port's reference impedance field under the S-parameters
takes a complex value too; a port with a load shows *its load, at each
frequency*, and **The ports' own** goes back to the run's. Touchstone files hold only real reference impedances,
so against a complex one the downloads keep the ports' own.

See the [design](design/network-parameters.md).

### Markers

Shift+click on a chart over frequency (or time) places a marker at the
nearest sample, drawn as a dashed line labeled M1, M2… A table under the
chart reads every curve at each marker, interpolated between samples;
goal lines are not read. A marker's position can be typed, and its Min
and Max move it to the smallest or largest value of the chosen curve in
the shown range, so zooming first searches a part of the band. Markers
stay while the view changes (dB, phase, impedance) and go with the page.

## Touchstone files

The same matrices as a Touchstone file, for circuit simulators and
scikit-rf:

```
GET /api/jobs/{id}/results/{output_id}/touchstone
GET /api/jobs/{id}/results/{output_id}/touchstone?reference_impedances=50&format=db
GET /api/jobs/{id}/results/{output_id}/touchstone?parameters=z&format=ri&frequency_unit=MHz
```

| Query | Values |
|---|---|
| `parameters` | `s` (default), `z` or `y` |
| `format` | `ma` (default: magnitude and angle in degrees), `db` (dB and angle) or `ri` (real and imaginary) |
| `version` | `1` or `2`; absent: 1 where one reference impedance serves every port, else 2.0, and always 2.0 for Z and Y |
| `reference_impedances` | Ω, comma-separated, one per terminal or one for all: for S, what it is renormalized to (absent: the result's own); for Z and Y in version 1, the one impedance they are normalized by (absent: 50 Ω) |
| `frequency_unit` | `Hz`, `kHz`, `MHz` or `GHz`; absent: the project's, GHz for a project in THz |

The answer is the file as `text/plain`, its `Content-Disposition` naming
it after the output: `S.s2p` for version 1, `S.ts` for version 2.0. Its
`!` comments name the job, project and output, the reference impedances,
and each port mode in matrix order with its reference plane; a run
stopped before its energy decayed adds a `! Warning:` line. These are
what the editor reads when the file comes back [as a
block](project/elements.md#reading-a-file). Version 2.0
gives `[Reference]` with an impedance per port, and Z and Y in Ω and S.
Numbers have ten significant digits; a NaN entry is written `NaN`.

- `not_found` as for the network request.
- `invalid_request`: version 1 with S against different impedances,
  impedances for Z or Y in version 2.0, different impedances for Z or Y
  in version 1, `THz`, or impedances that do not fit.

A sweep job's S-matrices also export as one MDIF file (`.mdf`), which
ADS, AWR and scikit-rf read as data swept over parameters:

```
GET /api/jobs/{id}/results/{output_id}/mdif?format=ri
```

It takes `parameters`, `format`, `reference_impedances` and
`frequency_unit` as Touchstone does. Each finished point is a block: its
parameters' values in project units as `VAR` lines, then `BEGIN ACDATA`,
version 1's option line, a `%` line naming the columns of each matrix
row (`n11x n11y n21x n21y n12x n12y n22x n22y` for a two-port), the
data and `END`. A block has one reference impedance for every port, and
the columns are named by port digits, so a file holds at most 9 ports.
Points that did not finish are named in the comments. In the GUI the
number format starts as dB and angle for S and as real and imaginary
parts for Z and Y, each kept as chosen; a
sweep point's S-parameters view has an **MDIF** button beside
**Touchstone**, and **Use as a block…** takes the S shown into an open
project as a Touchstone block.

```
! Project: RFID tag, dual band (Claude)
! Output: S, job b6f07ca0-509e-4909-a914-0080772834b2
! Reference impedances: 50 Ω
! Port 1: chip

VAR L = 60
VAR a = 5
BEGIN ACDATA
# GHz S RI R 50
% F n11x n11y
0.7 0.01615842825 0.9973849203
0.702 0.01978371321 0.9972650233
…
END

VAR L = 60
VAR a = 10
BEGIN ACDATA
…
```

See the [design](design/touchstone.md).

## VTK files

A field or scalar map on a rectilinear grid or a surface as VTK XML, for
ParaView, VisIt or PyVista:

```
GET /api/jobs/{id}/results/{output_id}/vtk
```

- A **snapshot** is one rectilinear grid, `.vtr`: the phasor's real and
  imaginary parts as vectors named by the field (`E_re`, `E_im`; `H`, `S`
  for the power flow, `J` for the current density), or the scalar
  (`w_e`, `w_m`, `p_loss`).
- A **surface** is polydata, `.vtp`: its triangles with the values as
  cell data, `J_s_re` and `J_s_im`, or `rho_s_re` and `rho_s_im`.
- A **series** is a zip of a file per frame, each with its time, and a
  `.pvd` collection of them, which ParaView opens as a time series.
- Coordinates are in m; an axis the result does not have is one point
  at 0. Each file has `material`, each point's material id, where the
  solver gives it (−1 where none). Values are Float64, appended raw.
- The `Content-Disposition` names the file after the output.
- `invalid_request` for an output that is no map, or one on scattered
  points; a zip past 4 GiB is refused too.

The GUI offers it as **VTK** under a map's **Data and downloads**.

## Resonances

The frequencies, decay rates and Q factors of the modes that ring in a
stored time signal after the drives end, fitted within a band:

```
GET /api/jobs/{id}/results/{output_id}/resonances?dataset=values
GET /api/jobs/{id}/results/{output_id}/resonances?dataset=e0m0.outgoing&column=1&band_start=4e9&band_end=6e9
```

| Query | Values |
|---|---|
| `dataset` | a real dataset of the output whose first axis is time: a probe's `values`, a port signals result's `incident` or `outgoing`; absent: the output's single time signal |
| `column` | the column of a `[time, terminal]` dataset (default 0) |
| `band_start`, `band_end` | Hz; absent: the frequencies of interest |
| `window_start` | s, where the fit starts; absent: when the last drive has ended |

The answer is JSON: the `band`, the fitted `window` (s), the `residual`
(the share of the signal in the band that the modes do not explain), and
`resonances`, ordered by frequency, each with `frequency` (Hz),
`decay_rate` (α, 1/s, the amplitude falling as e^(−αt)), `q` (π f / α),
and `amplitude` and `phase` (rad) at the window's start. Only decaying
modes within the band are listed. The Q is the loaded Q of what was
solved: losses, radiation and ports together.

- The window should hold a few periods of the band's width; a band
  narrower than its signal's resolution is `invalid_request`.
- A strong drive still on in the window spoils the fit: give
  `window_start` past it when drives are delayed in a combination.
- See the [design](design/resonances.md) for the method and how it
  compares with Meep's Harminv and CST.

## Diagnostics

The diagnostics a setup asked for (see
[Setups](project/setups.md#diagnostics)) come after the outputs, in the
index's `diagnostics`:

```json
{ "id": "energy", "name": "Energy", "terminal": { "excitation": 0, "mode": 0 },
  "values": {
    "stop": "the energy decayed",
    "final_level": { "value": -51.5, "unit": "dB" } },
  "arrays": {
    "time":   { "dataset": "e0m0.time", "shape": [56], "unit": "s", "dtype": "real" },
    "energy": { "dataset": "e0m0.energy", "shape": [56], "unit": "J/m²", "dtype": "real",
                "axes": ["time"] } } }
```

- What a diagnostic holds is the solver's own, so the shape is generic:
  **values** are numbers with an SI unit or text; **arrays** are datasets,
  each naming in `axes` the arrays its dimensions run along (none for an
  axis itself). Clients can plot any diagnostic without knowing it.
- `terminal` is the run's, or `null` for a diagnostic of the whole job.
  Dataset names are prefixed with the terminal like outputs'.
- A diagnostic a run cannot give (port signals without ports, materials
  over time without time-varying materials) is left out.

| Request | Answer |
|---|---|
| `GET /api/jobs/{id}/diagnostics/{diagnostic}/{dataset}` | The array as JSON, or `.npy` with `Accept: application/x-npy` |

## What was run

`GET /api/jobs/{id}/snapshot` gives the snapshot's `units`, `outputs` and
`excitations` as the editor gives them for an open project, so results can
be described as they were set up even after the project changed.

## Storage

```
~/.local/share/odezva/jobs/<job id>/
├── job.json        the job with its state
├── spec.json       the job spec
├── results.json    the results index
├── data.recording/ while it runs: time monitors' snapshots so far
└── data/
    ├── <output id>/<dataset>.npy   or .odz, packed
    └── diagnostics/<diagnostic id>/<dataset>.npy
```

The `.npy` files are exactly what `numpy.save` writes (format 1.0, complex
values as `complex128`), so you can also read them straight from disk.

Field monitors' arrays are packed, as their `precision` says: the index
gives such an array's `encoding`, and its file is `<dataset>.odz`. Each
frame (a snapshot of a time monitor; a frequency monitor's array is one)
is its values in that encoding, their bytes grouped by significance (each
value's first byte, then each value's second, …) and compressed with
zstd, so any frame reads alone:

```text
ODZARR01 | chunk 0 | chunk 1 | … | footer (JSON) | footer length (u64, little-endian)
```

The footer is `{ "dtype", "shape", "encoding", "frame", "offsets" }`:
`frame` values a chunk, and each chunk's offset with the end of the last.
A chunk is its scale (an f64: 1, or for `bits16`, `bits12` and `bits8` the
value of one step) followed by one zstd frame; values are little-endian
f64, f32, or signed 16- or 8-bit integers times the scale, complex ones as
real and imaginary parts in turn. Arrays sent as JSON carry `encoding` and
`frame` beside their values when packed.
Results stay until their job is deleted; closing or deleting a project
leaves its jobs.
