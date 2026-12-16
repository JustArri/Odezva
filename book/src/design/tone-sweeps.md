# Tone sweeps

A [conversion](conversion.md) divides the output at f + n·f_m by the
input at f. One broadband pulse gives every order at once only while its
band is narrower than f_m; wider, the orders land on each other and the
model warns `sidebands_overlap`. A tone sweep removes that limit: one run
per frequency, each driven by a tone narrow enough that its orders stay
apart, and each run keeps only its own frequency.

## What other tools do

- **Harmonic-balance and mixer simulators** (ADS, AWR) compute conversion
  matrices with one large-signal pump and small-signal tones: one
  linearized solve per input frequency. That is the frequency-domain
  form of this.
- **Time-domain tools** characterize mixers and modulated structures by
  single-tone runs swept in a script; CST and openEMS have no built-in
  sweep for it.

## The setting

| Setting | Values |
|---|---|
| `excitation` | `broadband` (default): the excitations' own signals; `tone_sweep`: one run per frequency |
| `tones` | runs per excitation, 2 to 10 000 (21): their frequencies spread evenly over the frequencies of interest, in place of `frequency_points` |

It is a solver setting, since how to drive a run is the solver's choice;
the outputs ask for the same conversions as before.

## The runs

- Each tone is a Gaussian at f_k, a quarter of the lowest modulation
  frequency wide either side at −20 dB, or half the tones' spacing when
  that is narrower. Its orders, f_m apart, cannot meet.
- Each run steps to its stop as usual. Its transforms at f_k, and at
  f_k + n·f_m for every conversion, replace the first run's there; every
  spectrum is divided by its own tone's transform at f_k.
- The mesh resolves the top tone's band too.
- What is not per frequency stays the first tone's run's: time signals,
  energy totals, bands' absolute spectra and the diagnostics. A field
  monitor at a frequency takes the tone nearest it.

The model still warns `sidebands_overlap`, since it does not know the
setups' solver settings; the warning says a sweep keeps the orders apart.

## Where we differ

- **Built into the setup**, not a script around runs: one job, one
  result, the same outputs.
- **Narrow Gaussians, not steady sines.** A steady sine needs its
  transient to die out; a Gaussian ends, so the energy-decay stop works
  as usual.

## Tests

- A modulated sheet over 3–7 GHz, four times wider than its 1 GHz
  modulation, swept with 5 tones: orders ±1 match the first-order theory
  within 2 %, order 0 is 1 within 1 %.

## Later

- **Renormalizing conversion matrices.** A renormalized wave at f mixes
  every order converting into f, so S′ = (S − Γ)(I − ΓS)⁻¹ needs the
  columns for inputs at f + m·f_m. A sweep can give them when its tones
  lie on a grid commensurate with f_m; the request would then solve
  across every port and order. It is left for a post-processing request
  on such sweeps.
