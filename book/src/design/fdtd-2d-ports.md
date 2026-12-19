# 2D FDTD ports

Status: agreed and built on 2026-12-16; see [As built](#as-built).

Phase 4 of the [2D FDTD](fdtd-2d.md#phases): waveguide ports in 2D, with
the S-parameters, reference planes, port signals, energy balance and
extrapolation 1D has. In 1D a port's mode is a TEM wave and the face is a
point. In 2D the face is a line that crosses whatever reaches it (a slab
guide, a parallel-plate line, a photonic-crystal line defect), so a
port's modes come from a **mode solver** along that line, and waves go
in and come out by **mode profiles** instead of the field at one node.

What this phase gives users: S-parameters of 2D guided-wave devices
(bends, splitters, couplers, filters, ring resonators, tapers, horns fed
by a guide), and of periodic cells at normal incidence, whose ports'
modes are then the Floquet orders.

## A port in 2D

The project model keeps `waveguide_port`; 2D widens where it sits and
what its modes are.

```json
{ "name": "in", "signal": 0,
  "kind": { "type": "waveguide_port", "face": "z_min",
            "region": { "start": "-4", "end": "4" },
            "modes": [ { "type": "eigenmode", "system": "te_y", "number": 1 },
                       { "type": "eigenmode", "system": "tm_y", "number": 1 } ],
            "reference_plane": "10" } }
```

| Field | 2D |
|---|---|
| `face` | any of the four: `x_min`, `x_max`, `z_min`, `z_max` |
| `region` | optional `{ start, end }`, constant lengths along the face's own axis (x on z faces, z on x faces): the stretch of the face the port takes. Absent, the whole face |
| `modes` | at least one; each a terminal, as in 1D |
| `reference_plane` | as in 1D, along the mode instead of the medium |
| `reference_impedance` | not in phase 4 (see [Impedance](#impedance)) |

- **`eigenmode { system, number }`**: the `number`-th mode (from 1) of
  that system, ordered by falling effective index at the
  [mode frequency](#frequencies), as CST numbers its port modes. `system`
  is `te_y` (E along y) or `tm_y` (E in the plane), the GUI naming them
  "E along y" and "E in the plane" as elsewhere.
- **`tem { polarization }`** stays, for faces whose cross-section is one
  material or a parallel-plate line: it is `eigenmode` number 1 of the
  system its angle picks (0° and 90° on a face, as
  [project-2d](project-2d.md) defines them). Other angles mix the
  systems and are a `dimension_mismatch` in 2D: list two modes instead.
- **Regions** let several ports share a face, as a splitter's two
  outputs do. Regions on one face may not overlap (`port_conflict`);
  the face outside them stays an open face. A region must lie inside
  the extent along its axis (`outside_domain`).
- Modes of one port must differ (`port_conflict`); being eigenmodes of
  one line, they are orthogonal, so 1D's rule that modes on a face be
  perpendicular becomes this.
- The face must be `open`, as in 1D (`boundary_mismatch`).

These are project-model rules, checked by the editor for every solver;
the 1D FDTD keeps taking `tem` only and reports `eigenmode` as
`unsupported`, and 1D projects refuse `region` (400, as for other 2D
fields).

## The mode solver

Each port solves for its modes on the grid's own line, with the grid's
own operators, so a mode is an exact mode of the discretized guide and
launching it leaks nothing:

1. **The line**: the row (or column) of the grid at the port's measuring
   position, from the region's start to its end, or across the extent.
   Each component sees the material the main grid gives it there, averaged
   over its dual cell, so subpixel averaging carries over.
2. **The eigenproblem**, per system, for a wave e^{−jβn} along the face's
   inward normal n:
   - TE_y, unknowns Eᵧ on the line's nodes:
     κ² μ_t⁻¹ Eᵧ = k̃₀² εᵧ Eᵧ + D (μ_n⁻¹ D Eᵧ),
   - TM_y, unknowns Hᵧ on the cells:
     κ² ε_t⁻¹ Hᵧ = k̃₀² μᵧ Hᵧ + D (ε_n⁻¹ D Hᵧ),
   with relative ε and μ, D the grid's difference along the line, t and n
   the in-plane axes along and across the face (so diagonal anisotropy
   enters as each component sees it), k̃₀ = (2/cΔt) sin(ωΔt/2) the
   grid's free-space wavenumber, and κ its longitudinal one,
   κ = (2/Δn) sin(βΔn/2), which gives β. With
   the dual-length weights both are symmetric tridiagonal, generalized
   by a positive diagonal: a few of the largest eigenvalues come by
   bisection with Sturm counts and inverse iteration, in microseconds
   for lines of thousands of cells. No new dependency.
3. **Ends of the line**: an electric wall where the face meets an
   `electric` face, a magnetic one at a `magnetic` face, a periodic
   closure at a `periodic` face (Floquet order 0 is then mode 1). At an
   open end, and at the ends of a region, an **electric wall**, as CST
   puts one around every port: a guided mode has decayed there anyway,
   and a mode that has not is the port's fault, which the solver
   reports (see [Checks](#checks-and-warnings)).
4. **Losses**: conductivity at the face makes the problem complex
   symmetric. The lossless modes come first, then each is refined by
   complex Rayleigh-quotient iteration from its lossless pair, giving a
   complex β. Profiles are normalized with the unconjugated product, as
   for lossy guides.
5. **Normalization**: each mode carries 1 W per meter of y,
   ½ Re ∫ (e × h\*)·n dt = 1, with h from e by the grid's own curl, and
   e's sign fixed so its largest component is positive, so profiles are
   repeatable between runs.

Materials the general update takes (dispersive, varying, nonlinear) stay
off open faces, as phase 2 requires, so the line always sees plain
media; ports in dispersive guides come with dispersive PML, later.

## Frequencies

A mode's profile and β change with frequency in any guide that is not
one material. The design separates what has to be one profile from what
can follow the frequency:

- **Launching** uses the profile at one frequency, the **mode
  frequency**: the setting `port_mode_frequency`, by default the middle
  of the frequencies of interest. It is an error for a driven mode to be
  below cutoff there.
- **Measuring** follows the frequency. Overlaps are linear in the
  profile, so the solver takes each mode's profile at K Chebyshev nodes
  across the band (`port_mode_samples`, default 5; 1 means the mode
  frequency only), records the overlap of the line's fields with each of
  them every step, and at each frequency point combines the K transforms
  with the interpolation weights of that frequency. The cost is K
  overlaps per mode per step, a few line sums, instead of a Fourier
  transform of the whole line at every frequency point; the solver
  checks the interpolation against a direct solve between the nodes and
  reports its error in the ports diagnostic.
- **β(f)** comes from a mode solve at every frequency point after the
  run (cheap), for reference planes and the diagnostic.

## Launching

A driven mode enters through a total-field/scattered-field **line**
just inside its face (or region), as plane waves enter through the TF/SF
box: the incident field on the line is the profile times a 1D wave from
an auxiliary grid along the normal, whose medium is tuned so that its
discrete wavenumber equals the mode's κ at the mode frequency. At that
frequency the leak behind the line is at rounding level; elsewhere the
mismatch of β(f) and of the profile leaks a little into the scattered
region, where the PML takes it, and launches a little of other modes,
which the measurement sees (below). The wave carries 1 √(W/m) at the
signal's peak, as 1D ports carry 1 √(W/m²).

A TF/SF line ends where the port ends. At a region's ends the incident
field stops; the step there radiates a little, which is why the mode
should have decayed before the region's edge.

## Measuring

Each port records E and H on a **measuring line** a cell inside its
TF/SF line, in the total field (H brought to E's time by the half-step
phase). For mode m, with profile (e_m, h_m) at a frequency,

  a_m = ½ (⟨E, h_m⟩ + ⟨e_m, H⟩),   b_m = ½ (⟨E, h_m⟩ − ⟨e_m, H⟩),

the forward (incoming) and backward (outgoing) amplitudes, with
⟨E, h⟩ = ∫ (E × h)·n dt over the line, as Meep's and Lumerical's mode
expansions do. They are power waves: |b_m|²/2 is the power mode m
carries out, in W/m.

- **S-parameters**: S_ij = b_i / a_j from terminal j's run, with a_j
  measured rather than assumed, so whatever the off-frequency launch did
  to its strength is divided out. What it launched into *other* incoming
  modes (a_k, k ≠ j) is a small error that one run per terminal cannot
  remove; the diagnostic reports it as the launch's purity, and joint
  runs or a combination can remove it exactly if it matters.
- **Reference planes** move along the mode: a and b shift by e^{±jβ(f)d}
  with β from the per-frequency solve, so dispersive guides de-embed
  correctly. This replaces the per-terminal `reference_delays` of the
  S-matrix result by `reference_phases` (rad, `[frequency, terminal]`),
  in 1D too, where they are 2πfτ; no migration is needed before release.
- **Below cutoff** a mode carries no power and S is not defined there:
  its S-entries are 0 at those frequencies, and the result's
  `cutoff_frequencies` (Hz, per terminal) say where. A run whose band
  reaches below a driven mode's cutoff warns: near cutoff the group
  velocity falls to 0 and the run rings long.

### Impedance

Unit-power modes need no impedance: S is referred to them, as in Meep,
Lumerical and CST's default "normalized to the port impedance". The
result's `wave_impedances` hold each mode's field-weighted wave
impedance, ∫|e_t|² dt / ∫(e_t × h_t\*)·n dt in Ω (ωμ/β for TE and
β/(ωε) for TM in a homogeneous face), which conversions are referred to
as in 1D.

A **line impedance** (`reference_impedance`, renormalizing, the TDR)
needs a voltage, which needs a path: CST asks for an integration line
for that. Until each mode can take one
([design](port-line-impedance.md)), `reference_impedance` on a 2D port
and TDR on one are `unsupported`.

## Checks and warnings

Before running, at the start of a run, and in `POST /api/jobs/port-modes`
(below):

- **A driven mode does not exist** at the mode frequency (fewer
  propagating modes of that system than its number): the job fails,
  naming the port and how many modes propagate.
- **The mode reaches the port's edge**: more than 1 % of its power in
  the outer tenth of the line. Warning: widen the region or the domain.
- **Higher modes not listed**: a mode of the line that propagates within
  the band but is not among the port's modes takes power the S-matrix
  does not show. Warning, as CST gives; the energy balance shows how much
  ([below](#energy-balance-and-port-signals)).
- **The face is not uniform**: the cells between the face and the
  measuring line must see the face's cross-section, since the PML
  extends it outward; a structure that changes there is an issue on the
  port.

## Energy balance and port signals

- **Port signals** (and so extrapolation, resonances and TDR's future
  2D form) are the time series a_m(t) and b_m(t) from the profiles at
  the mode frequency, as CST's port signals are; their spectra are the
  wideband S-parameters' a and b only near that frequency, which the
  result says.
- **Energy balance**: each port mode takes |b_m|²/2. The power that
  leaves through a port's stretch of the face in modes it does not
  list is a row of its own, **other modes**, from the Poynting flux
  through the measuring line less the listed modes' share; open faces
  and the face outside regions take the flux through them, as plane-wave
  runs do now.
- **Joint runs**, active S-parameters, F-parameters, combinations and
  conversions carry over unchanged, on a and b.

## The ports diagnostic and checking modes before a run

- A `ports` diagnostic gives, per port, its line's coordinates, each
  listed mode's profile (e, h) at the mode frequency, β, effective index
  and wave impedance over the frequency points, its cutoff, the
  interpolation error, the launch's purity, and the line's other modes
  that propagate in the band.
- `POST /api/jobs/port-modes` takes a job spec and answers the modes
  without running, as `POST /api/jobs/mesh` answers the mesh: each
  port's first few modes of both systems with their effective indexes,
  cutoffs and profiles at the mode frequency. CST has "calculate port
  modes only" for the same reason: picking mode numbers needs to see
  them.

## GUI

- The excitation form in 2D offers all four faces, an optional region,
  and per mode the system and number.
- The 2D canvas draws a port as a bracket on its face (its region), with
  its name.
- A **port modes** view, from the route above: per port, a table of
  modes (system, number, n_eff, cutoff) and the selected mode's |E| and
  components along the face, drawn over the structure's cross-section;
  a mode can be added to the port from there.
- Results show S-parameters as they do in 1D, plus β and n_eff over
  frequency from the diagnostic.

## Settings

Added to `fdtd_2d`, group Ports:

| Key | Takes | Default |
|---|---|---|
| `port_mode_frequency` | a frequency within the band | the middle of the frequencies of interest |
| `port_mode_samples` | a whole number from 1 to 16: profiles across the band for measuring | 5 |

## Tests

- **Slab guide modes** against the analytic TE and TM dispersion
  relations of a symmetric slab: n_eff within 10⁻³ at 20 cells per
  wavelength, converging at second order with subpixel averaging.
- **Parallel-plate line** (electric faces along the port): the TEM
  mode's impedance and cutoffs of the next modes against the closed form.
- **A straight guide**: |S₁₁| below −50 dB and S₂₁ = e^{−jβL} within
  0.1 % over a band where the profile changes, with 1 and 5 samples, to
  show what the interpolation buys.
- **A homogeneous face** gives the 1D results: the Bragg mirror and the
  dielectric slab in a periodic cell, run in 2D with ports, match the 1D
  FDTD's S-matrix.
- **A step between two slab widths**: |S₁₁|² + |S₂₁|² plus the other
  modes' and radiated shares equals 1 within 1 %.
- **Reference planes**: moving them by d shifts S by e^{−jβ(f)d}
  against a run with the guide d shorter.
- **A ring resonator** coupled to a bus: resonance frequencies against
  the ring's n_eff from the mode solver, the free spectral range against
  its group index, and the resonances' Q from the [resonance
  fit](resonances.md) against S₂₁'s dips.

Built on 2026-12-16 with these changes: the Bragg mirror is checked
against its layers' transfer matrices, which the 1D FDTD matches too; the
ring's dips are checked against the resonances a probe in the ring fits,
since a bend's n_eff is not the straight guide's (the free spectral range
comes within 10 % of the straight bus's group index). The Bragg test
found that a graded mesh's unequal half cells made the fill fractions of
faces on nodes off by up to 1/16; each half is now sampled on its own.

## Where we differ

- **CST** solves port modes with a 2D eigensolver on the port plane in
  3D, numbers them by propagation constant, puts electric walls around
  the port, and offers broadband mode calculation for inhomogeneous
  ports. We do the same in 1D on the 2D grid's line, with the grid's own
  operators (CST's port solver uses its own mesh of the port face), and
  make the band coverage an interpolation of overlaps rather than of
  injected fields: the launch stays one profile, the measurement follows
  the frequency.
- **Meep** launches eigenmode sources from MPB's continuous-space modes
  and decomposes fluxes by overlap; its forward and backward modes are
  not quite orthogonal at finite resolution. Solving on the discrete line
  removes that, and our ports are terminals of an S-matrix, not sources
  and monitors placed by hand.
- **Lumerical** has mode sources and mode expansion monitors, and
  separate "ports" that bundle both; its modes come from its finite
  difference eigenmode solver, profiles at one frequency or several.
  Ours are always the bundle.
- **Floquet ports**: with periodic faces along the port, the line's
  modes are the cell's Floquet orders at normal incidence; the orders
  ±n come as a standing pair (cos, sin) rather than as CST's +n and −n,
  which carry the same total power. Oblique incidence needs phase 3's
  Bloch faces.

## Not in phase 4

- `reference_impedance`, line impedances and TDR in 2D (phase 5, with
  voltage paths).
- Ports in dispersive, varying or nonlinear media at the face.
- Mode profiles that change during the run (time-varying faces).
- Ports at an angle to the grid, and on curved guides.

## As built

The decisions below were agreed as proposed. Differences from the plan
above:

- **Measuring by shape and per-frequency factors.** Profiles are
  interpolated by their shape alone and normalized exactly at each
  frequency; interpolating normalized overlaps was singular near cutoff.
  It also made a single sample accurate to 1 % in the slab test.
- **No energy balance, port signals or extrapolation in 2D yet**: 2D has
  no energy balance output, and port signals wait for it. The S-matrix,
  reference planes, joint runs and combinations work.
- **Not built**: the launch-purity and interpolation-error diagnostics,
  joint B·A⁻¹ S-matrices across modes, ports in lossy faces (refused).
  `reference_impedance` is refused when a run starts, not as a model
  check.
- **Tests built**: the parallel-plate and slab mode solvers against
  their closed forms, a Floquet pair, a straight slab guide in both
  systems with 1 and 5 samples, a parallel-plate TE cutoff, and the
  port-modes survey. The step, the reference-plane shift against a
  shorter guide, the 1D comparison and the ring are still to come.
- **Closed guides driven across their cutoff** ring for a long time,
  as in CST: the run warns, and its S near cutoff is only as good as the
  energy that has decayed.
- **The port modes view** sits in the setup form's Ports group and plots
  E along the face, without the structure behind it.

## For review

1. **Mode numbers from 1, by effective index**, as CST does. Ordering
   can change when the structure changes; the alternative is to match a
   mode by its profile to the one picked last, which makes a project
   depend on its last run. Proposed: numbers, with the ports diagnostic
   and the port-modes view showing what each number is.
2. **`reference_phases` replacing `reference_delays`**, in 1D as well,
   so both dimensions answer the same way.
3. **Regions in phase 4**, not later: without them a splitter or a
   coupler with two outputs on one face cannot be built, and they cost
   only the walls at the region's ends.
4. **No `reference_impedance` in 2D yet**: S referred to unit-power modes
   until voltage paths exist.
5. **Electric walls at open ends** of the port's line, as CST does,
   rather than PML in the mode solver: simpler and real-valued, at the
   price of a warning when a mode is not confined.
