# Extrapolating short runs

A resonant structure rings long after its drives stop: a Q of 1000 at
1 GHz decays by 1/e in 0.3 µs, so a run to −40 dB of energy takes
thousands of periods. Spectra and S-parameters need the whole decay,
because a truncated signal's Fourier transform ripples. Yet once the
drives have stopped, a linear structure's signals are sums of decaying
exponentials, its [resonances](resonances.md). Once the fitted modes
predict a signal, the rest of it adds nothing new and can be computed.

## What other tools do

- **CST**'s AR filter fits an autoregressive filter to a moving window of
  each port signal after the excitation ends.
  - **Online**, it fits the filter every few pulse widths and stops the
    run once the estimated error of the S-parameters it gives is below
    "Max. error for steady state". The check is on the port modes'
    S-parameters, not on the time signals, and only the S-parameter
    signals are checked and extended online.
  - **In post-processing**, it extends port, probe, voltage and current
    signals and adds results marked "(AR)".
  - Settings: the first time step (after the first maximum past the
    excitation), the filter's maximum order and the window's length
    relative to it.
- **Meep** leaves this to Harminv on a probe: its modes give the
  frequencies and Q, and users rebuild spectra from them. Its run
  conditions stop on field decay at a point.
- **openEMS** stops on energy decay only.

## The setting

Time-domain solvers that support it get a setup setting in the Stop
group:

| Setting | Values |
|---|---|
| `extrapolate` | `off` (default) or `on`: with the energy-decay stop, the run may also stop once the extrapolated spectra settle |
| `extrapolation_db` | dB, default −40 (1 %): how much the extrapolated spectra may still change between two checks, against their largest value |

The setting applies to the energy-decay stop only, since a fixed
duration is what the user asked for. A run extrapolates only when its
structure is linear and time-invariant: no diode, and no material or
element value that varies in time. Otherwise it runs to the energy
level, with a warning in the job's results.

## When a run stops

After the last drive ends, the run checks each signal that matters: each
port mode's outgoing wave, each source's voltage and current, and each
probe. It checks first 3 periods of the highest frequency after the
drives end, then each time a quarter of the time since they ended has
passed (and at least 3 periods later), so a long run checks only a few
dozen times. It stops only when two checks agree, so the first one can
come early: it used to wait 25 periods, which in a narrow band, such as
an RFID tag's 0.7–1.1 GHz, is 23 ns, longer than the tag rang down to
−40 dB; extrapolation never got a second check. With 3 periods the tag
stops at 24 ns instead of 33 ns, its S changed by under 2·10⁻³.

Checks cost: each fits up to 2000 samples with a prediction of order 60,
some 10 ms per signal. They may take at most a tenth of the run's
arithmetic, estimated from the fit's size against the cells updated per
step; a check comes no sooner than that allows. A 1D step is cheap, so
in 1D only long runs on fine meshes check at all; in 3D a step updates
millions of cells and checks are cheap beside it.

- **Fit and complete.** The modes are fitted to the signal from the
  drives' end up to now, and its spectrum is completed with them in
  closed form (below). The completed spectrum is divided by the
  excitation signal's, as S-parameters are, so a port wave's estimate
  is its column of S at each port mode.
- **Settling.** A signal's estimate has settled when it moved at most
  `extrapolation_db` (as an amplitude, against its largest value) since
  the last check. A signal that has decayed 80 dB below its peak
  settles at once.
- **Stopping.** Once every estimate has settled, the run stops with the
  last check's modes. Otherwise it goes on to the energy-decay level as
  before.

Like CST, it judges the result, the S-parameters, rather than how well
the modes predict the time signal: a fit may miss a weak mode by more
than the spectra care about, and the S-parameters at the frequencies of
interest are what the user reads.

The fit is the one [resonances](resonances.md) use, over the band from
DC to the highest frequency any spectrum is taken at. A band reaching DC
is fitted as a real signal, with every pole.

## Completing the spectra

At the stop, each running Fourier transform fed by a signal gets the
rest of its sum from the last check's modes in closed form:

Σₙ≥N x(tₙ) e^{−jωtₙ} = Σₖ Aₖ e^{σₖ(t_N − t₀)} e^{−jωt_N} / (1 − e^{(σₖ − jω)Δt}),

summed over each mode and its conjugate. This is exact for the fitted
modes and needs no further field steps.

| Result | Completed |
|---|---|
| S-parameters, active S, F-parameters | yes, from the port waves |
| Port signals' spectra | yes; their time signals stop at the run's end |
| Probe spectra, absolute spectra and conversion functions | yes |
| Source voltage and current spectra, delivered power | yes |
| The energy balance's totals | no: the energy each port took away and each source gave stays that up to the stop, like the energy stored and absorbed by then, so that the totals add up |
| Field monitors at frequencies, the power balance's spectra | no: they need the whole field. They keep the truncated sum, with a warning |

The [energy diagnostic](../results.md#diagnostics) records why the run stopped.

## Where we differ

- **Modes, not an AR filter.** CST predicts sample by sample with an
  autoregressive filter. Here the same linear-prediction fit gives
  modes, whose transform's tail is a closed form. The same modes answer
  the [resonances](resonances.md) request, so one method serves both.
- **Every recorded signal is checked**, probes and sources too, not only
  the S-parameter signals. Stopping when only some outputs are complete
  would leave the others truncated without notice.
- **No first time step, order or window to tune.** The fit starts when
  the drives end. Its order and window follow from the band and the
  samples. The settling check decides whether the fit is good enough,
  where CST asks the user to tune it.
- **Within the solver's run, not a separate result.** The spectra are
  simply complete. CST's post-processing mode adds "(AR)" curves beside
  the truncated ones; here the [resonances](resonances.md) request is
  the post-processing tool.

## Tests

- The closed-form tail of a mode's transform and of its square, against
  a long direct sum.
- A ringing Fabry–Pérot slab (ε_r = 100, Q up to 47), against a run to
  −100 dB, with the checks' budget lifted:
  - extrapolation at −60 dB stops it after under a third of the samples;
  - its S-parameters and probe spectrum match to 10⁻⁴ (1.6·10⁻⁵ found).
- The same slab with the budget: the run is too short to check, and goes
  on to the energy level.

Measured in a release build, on a 2 mm slab of ε_r = 10 000 with 200
cells per wavelength run to −100 dB, extrapolation at −60 dB stopped at
84 % of the steps with S within 1.7·10⁻⁴, saving only 4 % of the time.
The fit window, 25 ns at the band's rate, is short beside the modes' 66 ns
decay, so the completed spectra settle late.
- A time-varying material: no extrapolation, and its warning.
- In 3D, a guide with a stretch of εr 60 between its ports against a run
  to −100 dB on the GPU: extrapolation at −60 dB stops both the CPU and
  the GPU solver after about 35 % of the steps, S within 4·10⁻⁵.
- A field monitor at a frequency in an extrapolated run gets its
  warning.

## Later

- Longer fit windows for slow decays: fewer samples per band width, or
  fits over several decimations.
- Extending field monitors from a few sampled fields per mode (needs
  modal field shapes, as an eigenmode solver gives them).
- A post-processing request that completes a finished job's truncated
  spectra.
