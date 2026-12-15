# Signals

A signal is a waveform that [excitations](excitations.md) refer to. Signals
form a library, so several excitations can share one. A signal has no unit:
the excitation scales it.

```
Signal { name, kind }

kind
├── gaussian                                  the band of the frequency range
├── modulated_gaussian { center, bandwidth }  a band of its own
└── expression { waveform, duration }         any waveform of $t
```

## Gaussian

Every project has a built-in signal "Gaussian" (id 0). Its band is the
project's frequency range, so a run with it covers exactly the frequencies
you asked for. It can be renamed, but not deleted or changed. An excitation
without a signal uses it.

In a time-domain solver it is a cosine-modulated Gaussian pulse,

\\[ s(t) = e^{-\left((t - t_0)/\tau\right)^2} \cos\left(2\pi f_c (t - t_0)\right), \\]

centred on the band (f_c), with a width τ chosen so that its spectrum has
fallen to −20 dB (amplitude) at the band edges, and a delay t₀ so that it
starts at −120 dB.

## Modulated Gaussian

The same pulse over a band of its own: `center ± bandwidth / 2`. Both are
constant, positive frequencies; a bandwidth over twice the centre (a band
reaching below zero) is `out_of_range`.

## Expression

`waveform` is any expression of `$t` (in the project's time unit), and
`duration` (a constant, positive time) is when it ends: after that the
signal is zero.

```json
{ "name": "burst", "kind": { "type": "expression",
  "waveform": "sin(2 * PI * 3 * $t) * exp(-(($t - 2) / 0.5)^2)", "duration": "4" } }
```

Its band is not analysed, so a solver cannot size its mesh by it; the mesh
then follows the project's frequency range.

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
