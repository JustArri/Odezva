# Sparse Fourier transforms

A time-domain run turns its signals into spectra with running discrete
Fourier transforms: every step, each probe, port wave, field monitor and
energy-balance series adds its value times a phasor per frequency. With
many frequencies or a field monitor over many points this is a large part
of a step's work, while the fields rarely hold anything near the step's
own Nyquist frequency: the time step follows the mesh's stability limit,
far finer than the highest frequency of interest needs.

## The setting

The 1D FDTD's `fourier_sampling` setting (Results group) chooses how often
the transforms take a sample:

| Value | Samples |
|---|---|
| `every_step` (default) | every step, as before |
| `auto` | four per period of the highest frequency in the run, when the structure is linear and time-invariant; every step otherwise |
| `every` | every `fourier_every` steps (4 by default) |

A transform taking every n-th step from its first sample sums n·x(tₖ)
e^(−jωtₖ) over those steps: the same sum as every step wherever the signal
holds nothing that aliases onto the frequencies transformed. Every series
of a run, the excitation reference included, takes the same steps, so
ratios such as S-parameters and normalized spectra compare like with like.
Extrapolation completes a sparse transform with the tail of the same
sparse sum.

## Choosing n

The highest frequency the run transforms at, f_top, is the largest of:
the spectra and S-parameter frequencies, conversion orders' shifted
frequencies, a probe's or port-signal output's band end, and field
monitors' frequencies. The highest frequency in the run, f_max, is the one
the mesh resolves: of the project's range and the signals.

- `auto` takes n = ⌊1 / (4 max(f_top, f_max) Δt)⌋, at least 1. Sampling at
  4 f_max, content up to 3 f_max aliases only above f_max, so the
  excitation's whole band and anything the structure leaves in it come
  through unchanged. A diode, a nonlinear or time-varying material, or a
  time-varying or nonlinear element makes harmonics without bound, so
  `auto` samples every step whenever the model has a reason runs cannot be
  combined linearly, or an element varies in time.
- `every` checks that 1/(2nΔt) exceeds f_top and fails the run otherwise,
  naming the limit: a factor that cannot even resolve the frequencies
  asked for is a mistake, not a trade-off.

Time series (probe signals, port signals, field series) keep every step:
they are results of their own, not inputs to a transform. Only the running
sums are sparse.

## Elsewhere

- **Meep** decimates its DFT fields automatically
  (`decimation_factor`), choosing the factor from the Nyquist rate of the
  sources' and monitors' bandwidth; a user may set the factor instead.
  `auto` follows this, with a margin of two (four samples per period
  rather than two) since the fields of a resonant structure ring outside
  the source's nominal band.
- **CST** has no setting for it: its monitors sample on their own, and its
  documentation describes no subsampling of the transient solver's DFTs.
- **openEMS** samples its frequency-domain dumps at an interval derived
  from the highest frequency of interest, at least twice its Nyquist
  rate.

We keep `every_step` as the default so existing setups give bit-identical
results, and leave `auto` a choice a setup makes, since it depends on the
structure being linear.

## Tests

- A Gaussian pulse transformed every fifth sample gives the same sums as
  every sample below its Nyquist frequency.
- A lossy slab between two ports, with an E-field monitor and an energy
  balance: S-parameters, the monitor and the balance's material fractions
  with `auto` and `every 3` stay within 10⁻³ of every-step sampling.
- `every` 1000 on a 100 mm vacuum line fails with the frequency it
  cannot resolve.
