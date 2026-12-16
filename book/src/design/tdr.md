# TDR

Time-domain reflectometry shows the impedance along a line as a step
launched at a port sees it: flat where the line is matched, up at a
narrowing or a series inductance, down at a widening or a shunt
capacitance, each at the round-trip time to the place. It is how
connectors, packages and transitions are judged, and in 1D how a layered
structure looks from a port.

## What other tools do

- **CST** computes TDR as a result template on a transient run's port
  signals. With a step signal, Z(t) = Z₀ (i + o(t)) / (i − o(t)) from the
  step's amplitude i and the reflected signal o; with a Gaussian pulse
  (recommended, since a step never decays and has spectral zeros), from
  their integrals: Z(t) = Z₀ (∫₀^∞ i + ∫₀^t o) / (∫₀^∞ i − ∫₀^t o). The
  10–90 % rise time is 0.876 / f_max for a Gaussian from 0 to f_max. An
  option shifts t = 0 to where the step reaches half its height. A macro
  maps a TDR time back to a place in the structure.
- **HFSS** and **ADS** compute TDR from S-parameters by an inverse Fourier
  transform in low-pass mode: S on a grid of harmonics from DC, windowed,
  times a step's spectrum. **VNAs** do the same.
- **openEMS** leaves it to scripts on the port voltages and currents.

## The result

TDR needs the waves over time and a step's worth of DC in the incident
one, so it comes with [port signals](port-signals.md): their result gets

| Field | Values |
|---|---|
| `tdr_impedance` | real, Ω (per square in 1D), `[time, terminal]` on the waves' time axis; present when a listed port is driven with DC content |

For each listed port mode, with A(t) and B(t) the running integrals of
its incident and outgoing waves:

Z(t) = R (A(t) + B(t)) / (A(t) − B(t)),

R its reference impedance. Since V = √R (a + b) and I = (a − b)/√R, this
is ∫V / ∫I: the impedance the integrated signal, a smooth step, sees at
the port. Once the incident pulse has passed, A is its total and the
formula is CST's.

- A port mode has a TDR only when its incident wave carries DC:
  |∫a dt| at least a tenth of ∫|a| dt. A [Gaussian pulse without a
  carrier](../project/signals.md) from 0 Hz does; the default Gaussian
  over the frequencies of interest and a Ricker wavelet do not. Others'
  entries are NaN, and without any such port the field is absent.
- Before the step rises (|A(t)| under 1 % of its final value) the
  entries are NaN.
- The rise time is the signal's: 0.876 / f_max for a Gaussian pulse to
  f_max. A shorter rise time resolves closer features and needs a finer
  mesh.
- With [reference planes](reference-planes.md) the waves are still at
  the port, so the profile starts at the port's face.
- In a run that drives several ports, each driven port's profile is
  taken with the others on: an active TDR.
- [Combinations](../jobs.md#combining-runs) compute it again from the
  combined waves.

## Where we differ

- **From the time signals, not from S.** S-parameters here cover the
  frequencies of interest on the setup's grid, not a harmonic grid from
  DC, so a low-pass inverse transform would need a separate run setup.
  The port waves are exact in time; the step is the signal's integral,
  as in CST.
- **∫V / ∫I with the running incident integral**, not the total: the
  same once the pulse has passed, and correct for a reference impedance
  other than the line's, where the incident wave referred to it keeps
  changing.
- **Part of port signals**, not a template of its own: the waves are
  stored already, and the profile costs one pass over them.
- **No shift of t = 0.** The time axis is the run's, so it lines up with
  the waves.
- **No distance axis yet**: the time is the round trip, and a distance
  needs the speed along the line, which varies in a layered structure.

## In the GUI

The port signals view gets a TDR chart of each port's profile over
time, with a dashed line at its reference impedance.

## Tests

- A smooth step into a line that reflects −1/3 after a delay (the
  formula alone): the line's impedance, then half of it; NaN before the
  step and for a port not driven; none for a pulse without DC.
- With a Gaussian pulse from 0 to 10 GHz in the 1D FDTD, against the
  step's half height:
  - a slab of ε_r = 4 from 50 to 100 mm: η₀ before its front face,
    η₀/2 between the round trips to its faces (to 10⁻⁶), back to η₀
    after, within 2 % while the reflections inside die out;
  - a 200 Ω sheet: R η₀ / (R + η₀) after the round trip, to 10⁻⁵;
  - a 50 Ω reference impedance on the 377 Ω line: 377 Ω throughout;
  - the default Gaussian gives no profile.

## Later

- A distance axis, from the speed of the medium along the line.
- TDT: the transmitted step at another port.
- Cross-probing: a TDR time marked in the structure.
