# Resonances

A resonator answers a pulse by ringing: after the drives stop, a probe or
a port sees a sum of decaying sinusoids, one per mode,

x(t) = Σₖ Aₖ e^{−αₖ t} cos(2π fₖ t + φₖ).

Each mode's resonance frequency fₖ and decay rate αₖ give its quality
factor Qₖ = π fₖ / αₖ: how many radians the field rings for its energy to
fall by e. Filters, cavities, Fabry–Pérot slabs, antennas and metasurfaces
are judged by them. Fitting them also helps when a run is too short: a
high-Q resonance needs a run of many Q periods to decay, but the fit
needs only a few.

## What other tools do

- **CST**:
  - The eigenmode solver gives the frequencies of closed structures.
  - "Loss and Q" computes Q by perturbation from a field and the
    materials' losses.
  - The transient solver's AR filter fits an autoregressive model to a
    short stretch of the port and probe signals. It predicts the rest of
    each signal so a resonant run can stop early.
  - A filter macro derives the loaded Q from the group delay of S.
- **Meep** runs Harminv on a probe's field after the sources are off. It
  uses filter diagonalization over a frequency band and gives each mode's
  frequency, decay rate, Q, complex amplitude and an error estimate. This
  is how Meep users find resonances and Q factors.
- **HFSS** and **COMSOL** give frequencies and Q from their eigenmode
  (eigenfrequency) solvers, as complex frequencies of the lossy or open
  structure.
- **openEMS** leaves it to scripts, often harminv itself.

## The result type

A resonance is a property of the structure, not of the solver that finds
it. Core defines one type that every source fills in the same way:

| Field | Values |
|---|---|
| `frequency` | Hz |
| `decay_rate` | α, 1/s: the amplitude falls as e^{−αt} |
| `q` | π f / α |
| `amplitude`, `phase` | the mode's amplitude (the signal's unit) and phase (rad) at the fit window's start, where the source measures one; absent from an eigenmode solver |

A set of resonances also records how it was found and how well the fit
matches: the band, the window and the relative residual.

- **Today**, from any stored time signal: a field probe's values, or a
  column of a port signals result's waves. That covers time-domain
  solvers.
- **Later**, the same type from:
  - spectra, an S-matrix, or a frequency-domain solver's sweep, by a
    rational fit (vector fitting);
  - an eigenmode solver, as its result directly.

  None of them changes the type, the request or the GUI.

## The request

A read-only request on a finished job's result, like the
[network request](network-parameters.md):

```
GET /api/jobs/{job}/results/{output}/resonances
GET /api/jobs/{job}/results/{output}/resonances?dataset=…&column=1&band_start=4e9&band_end=6e9
```

| Query | Values |
|---|---|
| `dataset` | a real dataset of the output's results whose first axis is time: a probe's `values`, a port signals result's `incident` or `outgoing`; absent: the output's single time signal |
| `column` | the column of a `[time, terminal]` dataset (default 0) |
| `band_start`, `band_end` | Hz; absent: the project's frequencies of interest |
| `window_start` | s, where the fit starts; absent: when the last drive has ended, its delay included |

It answers JSON:

```json
{
  "band": { "start": 1e9, "end": 1e10 },
  "window": { "start": 2.1e-10, "end": 6.4e-9 },
  "residual": 3e-7,
  "resonances": [
    { "frequency": 5.03e9, "decay_rate": 4.1e7, "q": 385.4, "amplitude": 0.42, "phase": 1.2 }
  ]
}
```

- The resonances are ordered by frequency. Only decaying modes within the
  band are listed.
- `not_found`: no such job, output or dataset.
- `invalid_request`:
  - a band that is not positive and increasing;
  - a dataset that is not real or has no time axis;
  - a column out of range;
  - a window shorter than a few periods of the band's width.

## The fit

1. **Window.** Take the samples from the window's start to the end of the
   run.
2. **Band.** Mix the signal down by the band's center f_c and low-pass
   it with a fourth-order cascaded moving average. Then decimate it to
   eight samples per band width, which leaves a few hundred to a few
   thousand samples. A linear filter keeps every e^{st} as it is, scaled by
   its response, so frequencies and decay rates are untouched. Amplitudes
   are divided by that response. A band reaching below a third of its own
   width is fitted as a real signal without mixing, since mixing would
   fold the negative frequencies into it.
3. **Poles.** Kumaresan–Tufts linear prediction:
   - backward prediction of order L, a third of the samples and at most
     60;
   - solved by a singular value decomposition truncated where the
     singular values fall below 10⁻⁹ of the largest;
   - the roots of the prediction polynomial: the modes' roots lie
     outside the unit circle and the extraneous ones inside, so the two
     separate cleanly.
4. **Amplitudes.** Least squares of the samples on the modes found.
5. **Residual.** ‖x − fit‖ / ‖x‖ over the window.

Each pole z = e^{(−α + j2πν)Δt} gives f = f_c + ν and the decay rate α.

The linear algebra is small (a one-sided Jacobi SVD and Aberth's root
iteration on matrices of at most a few thousand by 60), so it is written
in core rather than pulled in as a dependency.

## Where we differ

- **One result type for every source.** CST spreads the same quantity
  over eigenmode results, a loss post-processing step and a filter macro;
  here a time-domain fit, a later spectral fit and an eigenmode solver
  all give the same resonances.
- **A request on stored results, not an output.** As with Harminv, the
  fit runs on a probe after the drives end. Meep attaches it to the run;
  here the time signals are stored already, so the band and the window
  can change without a new run.
- **Linear prediction with SVD truncation instead of filter
  diagonalization.** Both fit the same model within a band. Linear
  prediction is shorter to write and exact on clean signals. The
  residual stands in for Harminv's per-mode error estimate.
- **No Q from losses by perturbation.** The fit gives the loaded Q of
  what was solved: losses, radiation and ports together. A breakdown into
  them is later work, once 3D fields exist.

## In the GUI

Field probe views and the port signals view get a Resonances section:
- the band (the frequencies of interest unless changed) and a "Find"
  button;
- for port signals, the port whose outgoing wave is fitted;
- a table of frequency, Q, decay rate and amplitude, with the window and
  the residual under it.

## Tests

- The math alone:
  - two damped cosines with known f, α, amplitude and phase, recovered
    to 10⁻⁶;
  - a mode outside the band is dropped;
  - noise at 10⁻⁶ still gives f and Q to 10⁻⁴;
  - a band from near DC is fitted as a real signal.
- In the 1D FDTD:
  - **Fabry–Pérot slab.** A lossless slab of ε_r between vacuum has
    modes at fₘ = m c / (2 n d). Its Q follows from the reflectance
    r = (n − 1)/(n + 1) at each face: α = −c ln(r²) / (2 n d), so
    Q = π fₘ / α. A probe inside it gives both to 10⁻³.
  - **The request.** Defaults, a port signals column, and the errors.

## Later

- Spectral fits of S-matrices and spectra (vector fitting), for
  frequency-domain solvers and for loaded Q from S.
- Eigenmode solvers giving the same resonances.
- Extrapolating short runs with the fitted modes (CST's AR filter): the
  next roadmap item.
- Q broken down into losses, radiation and ports.
