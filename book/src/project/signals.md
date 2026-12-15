# Signals

A signal is a waveform that [excitations](excitations.md) refer to. Signals
form a library, so several excitations can share one. A signal has no unit:
the excitation scales it.

```
Signal { name, kind }

kind
├── gaussian                                  the frequencies of interest
├── modulated_gaussian { center, bandwidth }  a band of its own
├── gaussian_pulse { max_frequency }          from DC, no carrier
├── ricker { peak }                           a wavelet with no DC
├── tone_burst { frequency, cycles }          a few cycles under a window
├── sine { frequency, ramp, duration }        one frequency, switched smoothly
└── expression { waveform, duration }         any waveform of $t
```

A signal's **band** is where its spectrum is within 20 dB of its peak. A
solver sizes its mesh by the highest frequency of the bands it runs, so
check that the band covers what you want to see. Every built-in waveform
peaks at about 1.

| Kind | Band | Good for |
|---|---|---|
| `gaussian` | the frequencies of interest | S-parameters over them |
| `modulated_gaussian` | `center ± bandwidth / 2` | a band of your own |
| `gaussian_pulse` | 0 to `max_frequency` | the shortest pulse; watching it travel |
| `ricker` | 0.196 to 2.21 × `peak` | a short pulse without DC |
| `tone_burst` | `frequency ± 1.65 frequency / cycles` | a pulse at one frequency |
| `sine` | `frequency ± 1 / ramp` | a steady state at one frequency |

**Pulse length and bandwidth go together.** A narrow band needs a long
pulse: a Gaussian over 1–1.1 GHz lasts about 70 ns, some 20 m of free
space, so in a small domain it fills everything at once and looks like a
standing wave. To see a pulse travel, use one whose band is wide compared
with its center, such as a `gaussian_pulse`; spectral results are divided
by the signal's spectrum, so they are the same whatever pulse covers the
range.

A signal whose band does not cover the frequencies of interest gets a
`band_not_covered` [warning](model.md#warnings): the run goes ahead, but
spectral results where the pulse is weak may be noisy.

## Gaussian

Every project has a built-in signal "Gaussian" (id 0). Its band is the
project's frequencies of interest, so a run with it covers exactly the frequencies
you asked for. It can be renamed, but not deleted or changed. An excitation
without a signal uses it.

In a time-domain solver it is a cosine-modulated Gaussian pulse,

\\[ s(t) = e^{-\left((t - t_0)/\tau\right)^2} \cos\left(2\pi f_c (t - t_0)\right), \\]

centered on the band (f_c), with a width τ chosen so that its spectrum has
fallen to −20 dB (amplitude) at the band edges, and a delay t₀ so that it
starts at −120 dB.

## Modulated Gaussian

The same pulse over a band of its own: `center ± bandwidth / 2`. Both are
constant, positive frequencies; a bandwidth over twice the center (a band
reaching below zero) is `out_of_range`.

## Gaussian pulse

`exp(-((t - t₀)/τ)²)`, a single positive bump. Its spectrum is largest at
0 Hz and falls to −20 dB at `max_frequency`. It starts and ends at −120 dB.

## Ricker wavelet

The second derivative of a Gaussian, `(1 − 2a) e^(−a)` with
`a = (π f_p (t − t₀))²`: a positive peak between two negative lobes. Its
spectrum is zero at 0 Hz and peaks at `peak` (f_p). It starts and ends at
−120 dB.

## Tone burst

`cycles` periods of `sin(2π f t)` under a Hann window, so it starts and ends
smoothly at zero and lasts `cycles / frequency`. `cycles` is a positive
number, not necessarily whole.

## Sine

`sin(2π f t)` lasting `duration`, raised smoothly from zero over the first
`ramp` and lowered over the last. Use it to drive a structure into a steady
state at one frequency, for example for a time monitor. Ramps longer than
half the duration are `out_of_range` on `ramp`. Its band is `frequency ±
1/ramp`, where its spectrum is far below −20 dB: the band only sizes the
mesh.

All their parameters are constant and positive.

## Expression

`waveform` is any expression of `$t` (in the project's time unit), and
`duration` (a constant, positive time) is when it ends: after that the
signal is zero.

```json
{ "name": "burst", "kind": { "type": "expression",
  "waveform": "sin(2 * PI * 3 * $t) * exp(-(($t - 2) / 0.5)^2)", "duration": "4" } }
```

Its band is not analyzed, so a solver cannot size its mesh by it; the mesh
then follows the project's frequencies of interest.

## How solvers use signals

- Time-domain solvers use the waveform.
- Frequency-domain solvers use only the band.
- Spectral results (probe spectra, frequency monitors, S-parameters) are
  **divided by the signal's spectrum**, so they do not depend on the signal
  you chose, only on the structure.

## Preview

`GET /api/projects/{id}/signals/{signal_id}/preview?points=600` samples a
signal exactly as the solvers will: the waveform over its duration (project
time units) and its spectrum in dB (project frequency units). The GUI plots
it in the Signals section.

## Rules

- The model includes and checks only signals that excitations use.
- Deleting a signal an excitation uses is refused (409), with the list of
  users.
