# 2D FDTD Bloch-periodic cells

Status: decided on 2026-12-16 (designed and built autonomously, at the
user's request); phase 3 of the [2D FDTD](fdtd-2d.md).

A plane wave that crosses periodic faces at an angle needs the field on
one face to be the other's turned by a phase, e^{−jk_t P} over the period
P. The run keeps the transverse wavenumber k_t fixed (Bloch), as Meep and
Lumerical do: k_t = k sin θ at the center of the frequencies of
interest, so at another frequency f the wave crosses at
sin θ(f) = sin θ · f_c / f. A run warns when that angle moves more than a
degree over the band, and below the cutoff f_c sin θ, where the wave
would turn past 90°, it does not propagate at all. A fixed angle over a
band is one run per frequency band, or one job per angle (scripts and
agents submit them); a built-in sweep waits for parameter sweeps.

## Two real field sets

The field is complex. Two real field sets step its real and imaginary
parts with the same coefficients, materials, walls and PML; they meet
only where a periodic axis wraps. A ghost cell or a duplicate node takes
the value a period away times e^{∓jφ}:

    re' = re cos φ ± im sin φ,  im' = im cos φ ∓ re sin φ.

The H ghosts are written before E steps and the E duplicates after, for
both sets at once. The wrap is Hermitian (H to E carries e^{jφ} and E to
H its conjugate), so the scheme is stable at the uncut time step. Runs
without an oblique plane wave keep the single real set.

Everything the recording takes is linear in the field, so each set has
its own recording, and at the end every transform of the imaginary one
joins the real one's as `real + j imag`. Quantities summed over time
(energies, what crossed a line, what was absorbed) add, as |z|² =
re² + im². Time signals and snapshots show the real part. Extrapolation
is off in Bloch runs (its fits take real signals), and nonlinear
materials are refused (they need the real field).

## The incident wave

The total-field box has edges only along the open faces. Its incident
field comes from a 1D grid along the normal axis n that carries the
transverse wavenumber as a coupling term. With E_t = e e^{−jk_t t}, the
transverse H (TE_y) or the normal E (TM_y) is j e^{−jk_t t} times a real
third field:

- TE_y: ε ∂e/∂t = ∂h/∂n − k̃ g, μ ∂h/∂t = ∂e/∂n, μ ∂g/∂t = k̃ e;
- TM_y: ε ∂e/∂t = −∂h/∂n, μ ∂h/∂t = −∂e/∂n + k̃ f, ε ∂f/∂t = −k̃ h,

with k̃ = (2/Δ) sin(k_t Δ/2) on the mean transverse cell Δ, the 2D grid's
own wavenumber for that phase per cell, and the 1D grid spaced as the 2D
grid's cell at the face it enters by. Its nodes then coincide with the
2D grid's, and the two keep in step at every frequency: a TM_y wave
through an empty cell leaves 10⁻⁶ behind.

The 1D grid ends in a split-field PML that damps only the part of e (TE)
or h (TM) the normal derivative drives, so it is matched at every angle,
and a magnetic wall behind it. Without the wall, TM_y holds a mode
uniform along n at the cutoff frequency that no PML can take, and it
would drive the 2D grid there for ever.

## The PML in Bloch runs

At a fixed k_t a lossless structure has modes below the cutoff that are
guided along the periodic axis and evanescent along n, such as a
dielectric slab's. In the CPML such a TM_y field is only just passive: the
stretched normal permittivity ε/s gains what the other components lose,
and on the grid it slowly grew (by 10³ over some 30 000 steps), where a
closed cell without the PML kept its energy exactly. Neither a larger
shift α nor a graded κ cured it without spoiling the absorption. Bloch
runs add to the PML a matched loss of 2 % of its σ, the same rate σ/ε₀
for E and H, which is passive and damps the evanescent fields; it
reflects nothing at normal incidence and keeps a slab's error below
0.5 % at oblique incidence (10 % cost 1.5 %).

Those guided modes ring for good, as they should at a fixed k_t: the
energy may not decay to the stop level, and near the cutoff their
ringing leaks into the spectra. A source band well above f_c sin θ
avoids both.

## Tests

- **An oblique slab**, εr 4 and 10 mm thick, at 20° in a periodic cell,
  both systems: reflection and transmission against the Fresnel slab at
  each frequency's own angle, within 0.008 over 4.2–8.8 GHz.
- **Stability**: the same slab at 30°, guiding below its 3.25 GHz
  cutoff, over 10⁵ steps: the field does not grow.
- **A lossless grating**, 40 mm period at 20°, whose −1 order opens
  inside the band: what the faces take adds up to what comes in within
  0.3 %, with the run to −80 dB for its guided-mode resonances.
- **Waveguide ports** in Bloch runs are refused: their mode solver takes
  no Bloch phase yet.

## Where we differ

- **Meep** and **Lumerical** keep k_t fixed as here; Lumerical adds BFAST
  for a fixed angle and "stabilized" PML profiles for Bloch runs, whose
  instabilities it documents, as we found.
- **Tidy3D** offers a fixed angle too.
- **CST**'s time-domain unit cell runs normal incidence only; scan angles
  are its frequency-domain solver's.
