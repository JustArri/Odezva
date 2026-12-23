# 1D FDTD

`fdtd_1d`, the time-domain solver. It solves Maxwell's equations by finite
differences in time and space (FDTD) on a non-uniform Yee grid along z.

It supports everything the project format has in 1D: all four boundaries,
plane waves (elliptical too), waveguide and discrete ports, voltage and current sources, current densities, field sources, all signals and outputs, time- and space-varying
materials and Debye, Lorentz and Drude dispersion, electric and magnetic,
electric and magnetic loss tangents as their Debye terms, dispersion
tables as their fitted poles, one-port Touchstone blocks as sheets of
their fitted admittance, and circuits as sheets of their netlist.

## Settings

| Key | Group | Takes | Default |
|---|---|---|---|
| `cells_per_wavelength` | Mesh | a number above 0 | 20 |
| `min_cell_size` | Mesh | a length above 0 | 10 µm |
| `stop` | Stop | `energy_decay` or `duration` | `energy_decay` |
| `level_db` | Stop | a number below 0, in dB, when `stop` is `energy_decay` | −40 |
| `extrapolate` | Stop | `off` or `on`, when `stop` is `energy_decay`: stop earlier once the extrapolated spectra settle ([extrapolation](../design/extrapolation.md)) | `off` |
| `extrapolation_db` | Stop | a number below 0, in dB, when `extrapolate` is `on`: how much the extrapolated spectra may still change between checks, against their largest value (−40 dB is 1 %) | −40 |
| `time_limit` | Stop | `automatic` or `set`, when `stop` is `energy_decay`: when a run whose energy has not decayed ends; automatic is 100 × (signal length + one transit of the domain) | `automatic` |
| `max_time` | Stop | a time above 0, when `time_limit` is `set` | 100 ns |
| `duration` | Stop | a time above 0, when `stop` is `duration` | 10 ns |
| `excitation` | Results | `broadband` or `tone_sweep`: one run per frequency, each driven by a narrow Gaussian there, keeping only its frequency, so conversion orders never overlap ([tone sweeps](../design/tone-sweeps.md)) | `broadband` |
| `tones` | Results | a whole number from 2 to 10 000, with `tone_sweep`: runs per excitation, spread over the frequencies of interest in place of `frequency_points` | 21 |
| `frequency_points` | Results | a whole number from 1 to 1 000 000: frequencies of spectra and S-parameters over the project range | 1001 |
| `fourier_sampling` | Results | `every_step`, `auto` or `every`: how often the running Fourier transforms of spectra, S-parameters, field monitors and the energy balance take a sample ([sparse transforms](../design/sparse-transforms.md)) | `every_step` |
| `fourier_every` | Results | a whole number from 1, with `every`: steps between samples; the run fails if they cannot resolve the highest frequency it transforms at | 4 |
| `materials_step` | Diagnostics | a time above 0: how often `materials_over_time` samples | 0.1 ns |

## Fields

A run keeps its source's polarization, since materials are isotropic: E
along p = (cos α, sin α) and H along ẑ × p, so an x-polarized run has Eₓ and
Hᵧ and a y-polarized one Eᵧ and −Hₓ. The update works on the one transverse
pair. E sits on the
grid's **nodes** at whole time steps, H on the **cells** between them half a
step later (the Yee scheme).

## Mesh

The mesher is `rectilinear_1d`, whose settings are `cells_per_wavelength`
and `min_cell_size`; `POST /api/jobs/mesh` gives its mesh without running
([meshers](capabilities.md#meshers)).

1. **Breakpoints** at the extent's ends and at every object edge, so
   material interfaces fall on nodes. Breakpoints closer than
   `min_cell_size` merge.
2. Each segment between breakpoints gets **uniform cells** no longer than
   the shortest wavelength in its material divided by `cells_per_wavelength`.
   The shortest wavelength is at the highest frequency (the project's, a
   used signal's band end, a probe's band end, or the end of the
   frequencies of interest plus a conversion's furthest order, whichever is
   highest) and the material's largest refractive index (with dispersion,
   over the band, weighted by f / f_max: the shortest wavelength c / (f |n|)
   in the band sets the cells, so a plasma's large |n| far below its plasma
   frequency does not).
3. A node on an interface uses the average ε and σ of the cells beside it.

## Time step

0.95 of the stability limit, found from the largest Gershgorin row sum of
the update operator plus the squared natural frequencies of the dispersion
terms. On a uniform grid in vacuum this is the familiar Courant limit h/c;
on a non-uniform grid each region runs near its own limit.

## Boundaries

| Boundary | Implementation |
|---|---|
| `open` | 20 cells of graded (cubic) matched PML, backed by an electric wall. Reflects less than 10⁻⁴. |
| `electric` | E = 0 at the face |
| `magnetic` | H = 0 at the face |
| `periodic` | The grid wraps around |

An open face needs a **constant, linear, non-dispersive, isotropic material** at the
face, because the PML and the source plane assume one. Otherwise the job
fails and asks for padding of another material.

## Materials

- **Constant, non-dispersive** points use the classic update with fixed
  coefficients.
- **Varying or dispersive** points use the general update, which advances D
  (B) and recovers E (H) from it. So when ε (μ) changes in time, the flux
  stays continuous, as physics requires: a pulse in a medium whose ε_r jumps
  from 1 to 4 splits into a forward wave of 0.375 and a backward one of
  −0.125.
- **Nonlinear** points join the general update and recover E from D by
  Newton's method; their incremental permittivity must stay above what
  the time step allows. They need one polarization
  ([design](../design/nonlinear-materials.md)).
- **Lossy metal** is a perfect conductor inside; each face toward another
  material is a one-sided node with a sheet of its fitted surface
  admittance, whose heat is the metal's balance row
  ([design](../design/lossy-metal.md)). A face cannot share its node with
  a varying or dispersive material or a lumped element.
- **Anisotropic** materials fix the run's two systems to x and y, each with
  its own coefficients on a shared mesh and time step: E along x sees ε_xx,
  σ_xx, μ_yy and σm_yy, E along y the others
  ([design](../design/anisotropic-materials.md)).
- Conductivity is centered in time. Debye terms use the trapezoid rule,
  Lorentz and Drude terms a central difference.
- Varying properties are evaluated at each node (ε, σ) and cell center
  (μ, σ_m), every step if they depend on `$t`.
- **PEC** holds E = 0 on its nodes.

## Lumped elements

- Each element's z is a mesh breakpoint, so a node sits on it.
- The node's E and the element's state (an inductor's flux, a series
  branch's current and charge) advance together by the trapezoidal rule:
  the sheet's current averaged over the step enters the node's update, and
  the node solves for its new E exactly. That is second order and stable
  for any values, a short or an open included.
- Time-varying values are evaluated at every whole step.
- A **diode** sheet advances its junction voltage with the node: its
  charge by the change over the step, its current and series resistance
  by the trapezoidal rule. That gives one equation in the junction voltage
  that always has one root; a Newton iteration bracketed by bisection
  finds it to 10⁻¹³ relative. The energy books close to the order of the
  scheme. A biased diode runs around its operating point, found before
  the run from the bias. A parallel capacitance folds into the node's
  update, so the junction's equation keeps one unknown.
- A **circuit** sheet solves its netlist by modified nodal analysis inside
  the node's step: the field at the pin is a Thévenin source, the
  components follow the trapezoidal rule in charge and flux, and diodes
  add Newton iterations with SPICE's junction limiting. It starts from
  its DC operating point ([design](../design/circuits.md)).
- An element may not sit on a node of a time-varying, space-varying or
  dispersive material, on a perfect conductor, on the domain's faces, or
  on another element's node: the run fails and says which element.
- Sheets between ports, a Salisbury screen, a resistive sheet's balance
  and a modulated capacitance (against the modulated thin slab) match
  their closed forms within 1 %. A diode sheet at rest matches its
  small-signal circuit within 1 %, and one driven into breakdown and
  forward bias matches its circuit equation, integrated apart, within 2 %
  of the peak field. Biased diodes match their small-signal circuit at the
  operating point within 0.005 in S.

### Sampling before the run

Before running, each material is sampled over the space it fills (33 points
per region) and, if it varies in time, over the run (201 times). Values
outside the allowed ranges (ε_r, μ_r positive; σ, σ_m not negative) fail the
job with the material, place and time. The smallest ε and μ set the time
step and the largest index the cell size. If during the run ε or μ falls
below 0.95² of its sampled minimum, the job fails rather than go unstable.

## Sources

Each selected terminal (each plane wave, each port mode) is a separate run,
unless the setup [solves them together](../project/setups.md#solving-excitations-together):
then one run drives them all, each scaled and delayed, at any polarization.
A run holds E along the first drive's polarization, and when a drive
needs it, along the axis across it too: the two are independent in
isotropic media and step side by side ([design](../design/two-polarizations.md)).
An elliptical plane wave is two drives, one per axis. Power a waveguide
port's single mode does not take leaves through its face, and the energy
balance counts it as radiated there.
Plane waves and waveguide ports enter through a
**total-field/scattered-field** plane just inside their face, with the PML
behind it. A waveguide port mode launches a wave polarized at its angle, of
1 √(W/m²) at the signal's peak: E = √η · s(t).

A **discrete port** is a sheet solved with its node like a resistor
element of its impedance R, with its source V_s = 2√R · s(t) entering as
the current −V̄_s/R averaged over the step. Its node follows the
[lumped elements'](#lumped-elements) rules.

A **voltage or current source** is a sheet on its node too: a voltage
source sets E = V/p there each step (0 while idle), and its current is
what that takes; a current source adds J = −I/p averaged over the step,
and is left out while idle. What it delivers, Ē times the current it
drives, is the run's injected energy. See [Voltage and current
sources](../design/sources.md).

A **current density** gives each node in its region the current of its
dual cell there, K = ∫ J dz, added to the curl of H averaged over the step;
in general nodes it enters D's update, so it may sit in any material. See
[Current densities](../design/current-densities.md).

A **field source** is a total-field/scattered-field plane inside the
domain, launching the wave its data carries along its direction, one
drive per polarization, its samples joined by Catmull–Rom cubics. See
[Field sources](../design/field-sources.md).

## Outputs

- **Probes** record their field every step (H probes start half a step
  later) and keep a running Fourier transform over the setup's frequency
  points, divided by the signal's. With a band, a second transform over
  it, times the step: the absolute spectrum. With a conversion, one at
  every input frequency shifted by every order, divided by the signal's at
  the input frequency.
- **Monitors** record the nodes inside their region, or all of the
  extent's; a region narrower than a cell takes the nearest node. Their
  grid is those nodes, with H interpolated to them.
- **Frequency monitors** run a Fourier transform of the field (and of the
  signal) and divide.
  Power flow is ½ E × H\*, current density σE (a time-varying σ counts).
- **Time monitors** take a snapshot every n steps, n their `every` or,
  without it, the most steps that still give 20 snapshots per period of
  the highest frequency of interest (at least 1); without an end, until
  the run stops. E, current density and electric energy density are
  at E's time, H and magnetic energy density at H's, half a step earlier.
  Power flow and loss density, which need both, are at H's time with E
  averaged over the two steps around it. A series holds at most 100
  million values. The Mesh diagnostic and the mesh preview estimate, per
  time monitor, its steps between snapshots, its points and its memory.

## S-parameters

For each port run:

1. Each waveguide port mode's outgoing wave is the total E at its face node
   projected on its polarization, less, at the excited mode, the incident E
   (√η times the signal). Modes on a face are perpendicular, so a mode
   receives nothing from a run of the other.
2. A discrete port's outgoing wave is b = (E − V_s/2)/√R from E at its
   sheet projected on the mode's polarization, with V_s only in its own
   run: the power wave of its voltage E and the current it drives, referred
   to R.
3. With power waves a = E_inc/√η and b = E_out/√η (a = V_s/(2√R) for a
   discrete port), column *j* is S_ij = b_i / a_j from port *j*'s run, over
   the frequency points.
4. This S is referred to the faces as reference planes and to each
   waveguide port's wave impedance η, and to each discrete port's R. It is
   then renormalized to the reference impedances R (a discrete port's own,
   so nothing changes for it):

\\[ S' = C\,(S - \Gamma)(I - \Gamma S)^{-1} C^{-1}, \quad
\Gamma_i = \frac{R_i - \eta_i}{R_i + \eta_i}, \quad
C_i = \frac{\eta_i + R_i}{2\sqrt{\eta_i R_i}} \\]

The result lists the reference impedances used.

With a conversion, each port mode's outgoing wave is also transformed at
the shifted frequencies f + n·f_m, and S_ij,n = b_i(f + n·f_m) / a_j(f). That
matrix stays referred to the wave impedances η, which the result lists.

## Energy balance

- **Ports** take ½|b|² with b their outgoing power wave, as for the
  S-parameters. An **open face without a port** takes the same of the E
  leaving it (less the incident wave where the run's wave enters).
- **Materials** absorb ½ Re(E (σE + jωP)\*) at each node and ½ Re(H (σ_m H +
  jωM)\*) at each cell, with P and μ₀M the polarizations of the dispersion
  terms, times the node's or cell's length, inside the extent only (the PML
  is not a material). Each is a Fourier transform of every lossy node and
  cell over the frequency points, which costs about as much as a frequency
  monitor over the lossy region at each frequency point.
- The **totals** sum E·σE and E·dP/dt (and their magnetic twins) over the
  steps; the energy left in the domain is the extent's when the run stops,
  with ε and μ as they are then, and what the elements hold.
- **Elements** absorb ½ Re(E J\*), with J their sheet current. Their
  totals are their own books: what their resistances dissipated, what they
  hold at the end, and, for time-varying values, the difference between
  those and the work the field did on them, which is their `modulation`.
- **Modulation**: the update keeps D and B, so when a node's ε changes
  from ε₁ to ε₂ before an E update, its stored energy changes by
  ½ ε₁ E² (ε₁/ε₂ − 1) times its length, with E before the update; the same
  for μ at cells before an H update. Summed over the run, that is the
  `modulation` total.

Against the analytic slab, conductive, magnetic, Debye and magnetic Lorentz
slabs match their reflection, transmission and absorption within 1 % at
40 cells per wavelength, with a residual below 1 %.

## Stopping

- `stop: duration` runs for `duration`.
- `stop: energy_decay` checks the energy in the extent every 16 steps and stops
  once the signal has ended and the energy is `level_db` below its peak. It
  gives up, with a warning in the results, at its time limit: 100 ×
  (signal length + one transit of the domain), or `max_time`. No run
  exceeds 20 million steps.
- With a plane wave the peak is the incident pulse's, which crosses the
  domain whatever the structure scatters: measured against it, a weak
  scatterer's ringing was cut short (c32's spheres needed −60 dB). Such a
  run waits for the wave to cross the domain, one transit after its
  drive ends, and measures the decay against the energy left then, the
  scattered field's; what scatters less than −20 dB of the peak is
  measured against that, so the run goes at most 20 dB further below the
  peak than `level_db`. The 2D and 3D FDTD stop alike.
- A run that ends with the field still holding more than −40 dB of its
  peak energy, at its duration or its time limit and not extrapolated,
  warns that its spectra are of a truncated signal: above −20 dB they are
  unreliable near resonances, below it sharp resonances come out broadened
  and rippled. A run at its time limit below −40 dB says only that it fell
  short of its level.
- With `extrapolate: on` it also checks, 3 periods of the highest
  frequency after the drives end and then each time a quarter of the time
  since has passed, the spectra of each port wave, source voltage and
  current, and probe, completed from the modes they ring with and
  divided by the excitation's spectrum as S-parameters are. Once none
  moved more than `extrapolation_db` since the last check it stops, and
  every spectrum of those signals gets the rest of its transform from
  the modes in closed form.
  Checks may take at most a tenth of the run's arithmetic, so in 1D, whose
  steps are cheap, only long runs on fine meshes check at all. A run with a diode,
  a material or an element that varies in time is not extrapolated, with
  a warning; field monitors at frequencies and the power balance keep
  their truncated transforms, with a warning.

## Diagnostics

What a setup can ask the solver to keep (see
[Setups](../project/setups.md#diagnostics)); the [results](../results.md#diagnostics)
give each as named values and arrays. Grids include the PML and the PEC
node behind it; `extent_start` and `extent_end` mark the domain.

| Id | Per | Values | Arrays (against) |
|---|---|---|---|
| `mesh` | job | `dt`, `courant`, `nodes`, `cells`, `extent_start`, `extent_end`, `fewest_cells_per_wavelength` (in the extent, at `max_frequency`), `max_frequency` | `z` (nodes), `cell_z` (cell centers), `cell_size` and `cells_per_wavelength` (`cell_z`) |
| `materials` | job | | `eps_r`, `sigma` (S/m) and `pec` (1 at PEC nodes) against `z`; `mu_r` and `sigma_m` (Ω/m) against `cell_z`; at t = 0 |
| `materials_over_time` | job | `step` | `time`; `eps_r` and `sigma` against (`time`, `z`), `mu_r` and `sigma_m` against (`time`, `cell_z`) |
| `energy` | run | `stop` (why the run ended), `steps`, `peak` (J/m²), `final_level` (dB) | `time`; `energy` (J/m²) and `level` (dB below the peak) against `time` |
| `port_signals` | run | | `time`; `incident` (the excited port's) and `outgoing.e0m0`, … (each port mode's) against `time`, V/m |
| `excitation` | run | `amplitude` (V/m; V or A for a source) | `time`, `incident` against it; `frequency`, `spectrum` (V·s/m; V·s or A·s for a source, complex) against it |

- **Materials** are what the update uses: ε_r and σ at the nodes (averaged
  over the cells beside them), μ_r and σ_m at the cells, with the PML's
  graded conductivities. Varying and dispersive points give their current
  instantaneous values (dispersion terms are not included).
- **Materials over time** are sampled during the first run, every
  `materials_step` and at t = 0, and only for time-varying materials.
- **Energy** is sampled every 16 steps, whatever the stop criterion.
- **Port signals** are one value per step at each port mode's node: the
  total E projected on the mode's polarization, less the incident wave at
  the excited mode. Divided by the incident's, their spectra are the run's
  column of the S-matrix referred to the lines' own impedances (when the
  lines match), before it is renormalized to the reference impedances.
- **Excitation** is the incident E as injected (√η times the signal for a
  port, the amplitude times it for a plane wave), or a source's voltage or
  current, and its Fourier transform over the setup's frequency points.

## Progress

The job reports the phase (preparing, meshing, solving, post-processing),
the excitation being solved, the fraction done, and a message with the
simulated time and the energy level.

## Validation

The solver's tests compare it with analytic solutions:

- a pulse crosses vacuum unchanged in both directions and polarizations;
- the PML reflects less than 10⁻⁴;
- electric and magnetic walls reflect −1 and +1;
- lossless, lossy, magnetic and doubly conductive slabs match the analytic
  Fabry–Pérot field within 1 % at 3, 5 and 8 GHz, and so do Debye, Lorentz,
  Drude and magnetic Lorentz slabs, and slabs with an electric or a
  magnetic loss tangent match the exact Djordjevic–Sarkar ε or μ;
- a slab whose ε_r rises linearly in z matches a transfer-matrix solution;
- a time jump of ε_r splits a pulse as D and B continuity say, takes 3/8
  of the energy as the modulation total, with a residual below 2 %, and
  halves the frequency of what it lets through (ε 1 → 4);
- a 2 mm sheet with ε = 1 + 0.4 cos 2πf_m t radiates the first-order
  sidebands (ω ± ω_m) d Δε / (4c) to a probe and between ports within 1 %;
- power flow and port power match their definitions;
- probe spectra in vacuum are e^{−jkz} over the whole band;
- an empty line between ports and a slab between ports give the analytic
  S-parameters within 1 % up to 8 GHz;
- energy balances of lossy and dispersive slabs match their analytic
  reflection, transmission and absorption within 1 %, port balances match
  |S|²;
- each axis of an anisotropic slab matches the analytic slab of its own
  ε, μ and σ within 1 %, a wave at 45° is exactly the half-sum of the two,
  and its balance closes within 1 % with one row per face;
- a lossy metal (σ = 10³ S/m, and 10⁴ S/m with μ_r = 50) reflects
  |Γ|² = |(Z_s − η₀)/(Z_s + η₀)|² and absorbs the rest within 0.5 %;
- weak χ⁽²⁾ and χ⁽³⁾ slabs generate −(L/2c) d/dt(χE^n) within 1 %, and
  their books close to 10⁻³.
