# Conversion results

Status: agreed and implemented (2026-12-15).

Every spectrum a run gives is divided by the excitation signal's at the
same frequency: a transfer function H(f). That holds for materials that do
not change in time. A time-varying material moves energy to other
frequencies, and then:

- output at f comes from input at other frequencies; outside the signal's
  band its spectrum is nearly zero, so the division gives large numbers
  that mean nothing;
- results cover only the frequencies of interest, and the mesh resolves
  only up to their end, so sidebands above them are neither recorded nor
  resolved.

This design adds what a time-varying run can honestly give.

## Two cases

**Periodic modulation** at a frequency f_m, such as
ε(t) = ε₀(1 + m sin 2πf_m t), is linear and periodically time-varying.
Input at f leaves at f + n·f_m, for every whole order n:

Y(f) = Σₙ Hₙ(f − n·f_m) X(f − n·f_m).

When the signal's band is narrower than f_m, the shifted copies do not
overlap and one run gives every conversion function:

Hₙ(f) = Y(f + n·f_m) / X(f), over the frequencies of interest.

For ports this is the conversion matrix Sᵢⱼ,ₙ(f) = bᵢ(f + n·f_m) / aⱼ(f);
order 0 is the ordinary S-matrix.

**Any other time variation**, such as a switch or a ramp, has no such
matrix. What it can give is the spectrum as it is, not divided by the
signal's, over a band that includes where the energy went, and the energy
totals.

## In the project

```
field_probe   { field, component, position, band?, conversion? }
s_parameters  { ports?, conversion? }
energy_balance {}

band        { start, end }                            Hz, constants
conversion  { modulation_frequency, orders: { min, max } }
```

```json
{ "name": "sidebands", "kind": { "type": "field_probe", "field": "e",
  "component": "x", "position": { "z": "60" },
  "band": { "start": "0", "end": "5" },
  "conversion": { "modulation_frequency": "fm", "orders": { "min": -2, "max": 2 } } } }
```

- Both are options of the outputs that already exist, not new kinds: the
  position, the ports and their checks stay as they are.
- `band` asks for the **absolute spectrum** over it, the plain Fourier
  transform of the time signal (V·s/m for E), with the setup's number of
  frequency points. `start` is not negative and below `end`
  (`invalid_interval`).
- `modulation_frequency` is a positive constant. It may use the parameter
  the material's expression uses, so the two stay together. The solver
  cannot find a period in arbitrary expressions, and how to decompose a
  result is an analysis choice, so it belongs to the output.
- `orders` are whole numbers, `min ≤ max`, each within ±64
  (`out_of_range`).
- A signal whose band (at −20 dB) is as wide as f_m or wider makes the
  orders overlap; the model warns, `sidebands_overlap`, as it warns
  `band_not_covered`. Sweeping single tones over several runs would remove
  that limit later.
- f + n·f_m below zero is the conjugate mirror of the positive frequency,
  as for any real signal, and is given as such.
- Capabilities: `output_bands` and `conversion`. A frequency-domain solver
  has neither: it has no time signal, and no time-varying materials.

## In the solver

- The mesh and time step are sized for the highest frequency any output
  needs: a band's end, or the end of the frequencies of interest plus
  max(|min|, |max|)·f_m. Without that the sidebands would be numerical
  noise.
- A probe with a band runs a second Fourier transform over it; with a
  conversion, one over every shifted frequency f_k + n·f_m, divided by the
  signal's at f_k.
- S-parameters with a conversion transform each port's outgoing wave at
  the shifted frequencies. The conversion matrix is referred to each
  port's own wave impedance: renormalizing to the reference impedances
  would couple every order with every other, which is left for later.

## The energy balance

A time-varying ε or μ does work on the field. With the flux D kept
continuous, as the solver does, a change of ε from ε₁ to ε₂ changes the
stored energy by ½D²(1/ε₂ − 1/ε₁), and the same with B and μ. The solver
sums that over every step and point as the new total **modulation**, the
energy the modulation gave the field (negative when it took energy):

injected + modulation = ports + radiated + absorbed + stored + residual.

The energy still stored at the end uses the permittivities and
permeabilities at that time. With the term, a converged time-varying run
has a small residual again. The per-frequency balance stays as it is: for
a time-varying run it does not hold frequency by frequency, which the GUI
says.

## In the GUI

- The outputs editor gets the band and the conversion as optional groups
  of a probe, and the conversion of S-parameters.
- Results plot the absolute spectrum, and the conversion as one curve per
  order against the input frequency, in any complex view (|Hₙ| in dB by
  default), with a chooser of the matrix entry for S-parameters. Order 0
  of a reflection Sᵢᵢ also has VSWR, impedance and the Smith chart.
- The energy totals list the modulation.

## Checks

- A thin sheet with ε(t) = ε̄ + Δε cos 2πf_m t: to first order it radiates
  the sidebands E₁ = (ω + ω_m) d Δε E₀ / (4c) both ways; the probe's and the
  ports' order ±1 match it.
- A temporal switch of a slab from ε₁ to ε₂ while the pulse is inside:
  the wave keeps its wavelength, so its frequency becomes f √(ε₁/ε₂); the
  band spectrum behind the slab peaks there.
- Both runs' energy balances close within a few percent with the
  modulation term.

## Left for later

- Tone sweeps over several runs, for signals wider than f_m: done, see
  [tone sweeps](tone-sweeps.md).
- Renormalizing conversion matrices to reference impedances.
- Absolute spectra of the port waves and the energy spectra per frequency:
  done, in [port signals](port-signals.md).
- Time-varying dispersion terms.
