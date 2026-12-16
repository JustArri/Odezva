# 2D FDTD energy balance

Status: agreed on 2026-12-16 and built the same day (autonomously, at
the user's request);
the rest of phase 4 of the [2D FDTD](fdtd-2d.md#phases), after its
[ports](fdtd-2d-ports.md).

The energy balance says where a run's power goes: back into ports, out
through open faces, into lossy materials, and what is left over. 1D has it
for every run; 2D has none yet, and port signals and extrapolation wait on
it in the 2D design. This page brings the same output to 2D, per meter of
y (W/m, J/m), and adds what a plane wave on a scatterer needs: scattered
and absorbed power, so cross sections.

## What changes from 1D

In 1D an open face is a point, and what leaves through it is one wave b.
In 2D a face is a line, a plane wave is infinitely wide in an open
domain, and the power leaving a face is the **Poynting flux** through it.
So the balance measures fluxes on a closed contour instead of waves at
points:

- The **contour** is the line of nodes one cell inside every open face,
  joined at the corners into a rectangle, running along walls and across
  periodic faces where those bound it (no flux crosses them). It lies
  outside every total-field/scattered-field line (the plane waves' box
  and the ports' launch lines are two cells inside), so it holds
  scattered fields only.
- At each contour point the flux is the grid's own: on a z face
  S_z = E_x H_y − E_y H_x, on an x face S_x = E_y H_z − E_z H_y, with E on
  the node row and H the mean of the two rows beside it, as the ports
  measure (TE_y: E_y with H_x or H_z; TM_y: E_x or E_z with H_y). Each
  point weighs its share of the line, Δx or Δz.
- Frequency-domain powers are ½ Re(E H\*) from running transforms of E
  and H at their own times; time totals sum E·H̄ each step, H̄ the mean of
  the two H around E's time.

## Rows

| Row | What it is |
|---|---|
| `incident` | What the run's excitation brings in. A port: ½\|a\|², as in 1D. A plane wave: its flux into the contour, ½ Re(E_i H_i\*) over the faces it enters through, so the power through the contour's aperture |
| `ports` | Each listed port mode: ½\|b\|², as in 1D |
| `other_modes` (new) | Per port: the flux through its stretch of the contour less its listed modes' ½\|b\|²: power that leaves through the port in modes it does not list, or as radiation that is not guided |
| `faces` | Each open face, the stretches ports take excepted: the power leaving through it |
| `materials` | Each lossy material: ½ Re(E (σE + jωP)\*) and its magnetic twin, times each point's area |
| `scattered` (new) | Runs a plane wave drives: the scattered field's flux out of the whole contour |
| `intensity` (new) | Runs a plane wave drives: its intensity, W/m², so any row over it is a cross section, m in 2D |
| `residual` | `incident` less the rest |

**Faces with a plane wave.** The contour holds the scattered field S; the
total field is S + I, with I the incident field at each contour point,
which the solver knows. The power leaving a face is then the total
field's flux through it plus the incident flux that enters through it:

P_face = ∮ ½ Re(T × T\*)·n + P_in,face.

On the face the wave enters through, that is the reflected power; on the
face it leaves through, the transmitted power, the wave that passes
included. Summed over the contour, the total flux is minus what is
absorbed inside, so incident = faces + absorbed + residual holds whether
the domain is a periodic cell (where the aperture is the cell) or open
(where it is the contour's width as the wave sees it). The scattered
power is the scattered field's flux alone, and extinction is scattered +
absorbed; over `intensity` they are the scattering, absorption and
extinction cross sections that Mie theory gives.

**Ports.** A port's launch line is two cells inside its face, so its
stretch of the contour holds only waves leaving through it; its flux
there is everything that goes out of the port, and the listed modes'
share of it is ½|b|² each. Evanescent modes carry no power, so the rest is
the other modes' and radiation's.

**What a port brings in.** A port launches one profile, the mode
frequency's, across the band; away from that frequency the profile is not
quite the mode, and the difference goes into other modes and radiation.
Taking ½|a|² as incident would leave that power in the residual (3 % of
it in TM_y at the edges of a 7–10 GHz band, in the tests). So when a port
drives the run, `incident` is what its launch puts in: the flux across
the port three cells inside its face (where it measures, past the launch)
counted inward, plus what leaves through its stretch of the contour. The
listed mode's ½|a|² is then at most `incident`, and the balance closes
within 0.5 %.

**Side faces.** A face's row is the total field's flux plus the incident
power that enters through it. In an open domain the incident wave runs
along the side faces, and where the scattered wave interferes with it the
total flux there can be negative; the rows still sum to what the
scatterer does not absorb. `scattered` is the clean measure of what is
scattered.

## Totals

As in 1D: injected, ports (listed and other modes), radiated (faces),
absorbed, stored at the end (the extent's energy, as the `energy`
diagnostic and the energy-decay stop count it), modulation and residual;
radiation and total efficiency in runs a port drives. A plane wave's
injected energy is its flux into the contour over the run.

## Frequencies

A lossy region of N points needs a running transform per point and
frequency, as 1D does; in 2D N is an area, and 10 000 lossy points at 1001
frequencies would hold about 0.5 GB. So the 2D balance has a frequency
grid of its own: every k-th of the run's frequency points, k the smallest
that leaves at most **`balance_points`** (a new Results setting, 1 to
1001, default 101). Its `frequencies` say which; S-parameters keep all of
theirs. The contour costs little (a few thousand points).

## Port signals and extrapolation

Port signals in 2D are the time series of a and b of the profile at the
mode frequency, as the ports design said: a is the launch, b the
outgoing overlap with that profile. Their spectra are the S-parameters'
a and b near the mode frequency only, which the result says. Extrapolation
fits those series as in 1D; where a port measures with several profiles,
every profile's E and H overlaps are kept and fitted as series of their
own, the run stops early only when all of them have settled, and each
overlap's transform is completed, so the S-parameters taken from them
are too.

## Recording, shared with 3D

The contour is recorded by the shared recording through two additions:
a mesh offers **flux lines**, each a list of (E point, H point, weight,
sign) and the face or port stretch it belongs to, and the fields fill E,
H and the incident E and H at those points each step. The recording
transforms them and sums the fluxes; it does not know the dimension, so
3D's surfaces use the same.

## Tests

- **Vacuum**: a plane wave at 30° through an empty open domain: the
  scattered power and the residual below 10⁻³ of the incident.
- **Lossy slab** in a periodic cell, both systems: reflected, transmitted
  and absorbed against the slab formula within 1 %, and the totals'
  residual below 1 % of injected. (A lossy cylinder's absorption against
  the series is left for later; the slab checks the absorbed row.)
- **Dielectric cylinder**: the scattering width against the series
  within 2 %, the series checked against the optical theorem; the
  residual below 2·10⁻³.
- **Port runs**: the straight slab guide's balance closes within 0.5 %
  in both systems, the listed mode taking all but what the one launched
  profile puts elsewhere (below 0.2 % at the mode frequency); the slab
  step comes with the port tests.
- **Extrapolation**: a parallel-plate line through a ringing slab of
  εr 100 stops after two checks with S-parameters within 2·10⁻³ of the
  full run's.
- **Port signals**: a matched line's outgoing peak equals the incident
  one, delayed by the transit between the measurement lines.
- **Totals**: injected = ports + radiated + absorbed + stored + residual,
  residual below 1 % of injected.

## Where we differ

- **CST** reports, for a plane wave, the absorbed, scattered and
  extinction power and cross sections, and for ports the balance per
  port mode with "other modes" lumped in the port's power; we keep the
  other modes as a row of their own, so a port that leaks into a mode it
  does not list is visible.
- **Meep** gets fluxes from flux regions the user places and subtracts a
  normalization run's incident flux; we take the incident field from the
  run's own source, so no second run is needed.
- **Lumerical** has analysis groups (total-field and scattered-field
  boxes of monitors) that the user places; ours is the domain's own
  contour, always there.

## Not in this step

- Balances of the frequency-domain solvers in 2D (there are none).
- Power through internal surfaces the user places (power flow monitors):
  a later output, with the same flux lines.
