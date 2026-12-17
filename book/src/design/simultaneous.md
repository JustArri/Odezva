# Solving excitations together

A setup normally runs each terminal (each plane wave, each port mode, each
source) alone and builds S-parameters from the runs. A setup can instead
drive several terminals **together, in one run**: each with its own
amplitude and delay, on its own excitation's signal.

## What other tools do

- **CST** (Time Domain solver, "Simultaneous excitation"): an excitation
  list where each port mode has an amplitude, a time shift or a phase at a
  reference frequency (t = φ/(2πf<sub>ref</sub>)), and a signal. A
  simultaneous run gives no S-parameters; it gives F-parameters (spectra
  normalized to a reference signal) and active S-parameters
  S<sub>i</sub> = Σ<sub>j</sub> S<sub>ij</sub> a<sub>j</sub>/a<sub>i</sub>. Its "Combine results" sums sequential runs
  linearly instead, which only holds for linear structures.
- **HFSS** "Edit sources" is that linear superposition of solved ports.
- **Meep** and circuit simulators drive all their sources at once; a run
  is always "simultaneous", and S-parameters need one run per port.

The linear combination of separate runs is post-processing and cannot
model a nonlinear or time-varying structure; a real joint run can. Both
are here: the joint run as a setup option, and the combination as a job
over another job's runs ([Combining runs](#combining-runs)).

## The setup

```
setup { solver, settings?, excitations?, simultaneous?, diagnostics? }

simultaneous { drives: [Drive], reference_signal?, phase_frequency? }
Drive { excitation, mode?, amplitude?, delay?, phase? }
```

- `amplitude` is dimensionless, 1 by default; negative values flip the
  drive.
- `delay` is a time in the project's unit, 0 by default and not negative.
  The drive is zero before it.
- `phase` is an angle in degrees, 0 by default: a time shift of
  φ / (360° · f) at `phase_frequency` f, added to the delay, as CST's
  phase shift is. A negative phase is taken as its turn up to 360°
  (−90° shifts like 270°), which is the same at f and keeps a drive from
  starting before the run.
- `phase_frequency` is a frequency in the project's unit, positive; by
  default the middle of the frequencies of interest. It only says what
  the phases mean.
- `reference_signal` is the signal the run's spectra are divided by; by
  default the first drive's excitation's signal.
- `excitations` and `simultaneous` together are a `conflict`. No drives is
  `invalid_reference`, a mode the excitation does not have `out_of_range`,
  and a terminal driven twice a `conflict`. Driven excitations and the
  reference signal cannot be deleted while the setup uses them.

## Where we differ from CST

- **Delay and phase.** A time-domain run has a time shift; a phase only
  means a time shift at one frequency, which CST converts anyway. Both
  are here: a delay is exact at every frequency and also fits pulses that
  are not narrow-band; a phase is what an array's beam steering is
  written in, converted at `phase_frequency` (added on 2026-12-17 at the
  user's request).
- **One reference signal for spectra.** Outputs keep their usual meaning,
  "spectrum divided by the signal's", with one named signal. With drives
  on different signals this is CST's F-parameter normalization.
- **Active S-parameters, measured.** An S-matrix needs each port driven
  alone, so a joint run gives an S-parameter output's **active
  S-parameters** instead: for each listed port mode the run drives, its
  outgoing wave over its own incident one, Sᵢ = bᵢ/aᵢ, with the impedance
  it sees, Zᵢ = Z<sub>ref,i</sub>(1 + Sᵢ)/(1 − Sᵢ). Like CST's, they are measured in the run,
  so they also hold for nonlinear structures at the drive level used,
  where Σⱼ Sᵢⱼaⱼ/aᵢ from single runs would not. With them come the
  **F-parameters** of every listed port mode, driven or not: its incident
  and outgoing waves over the reference signal's spectrum, as CST gives
  them. A port the run does not drive has outgoing F-parameters only, the
  waves it receives; with one plane wave as the drive, these are what each
  port picks up. The model does not ask the setup to excite every port.
- **Sources join in.** Ideal voltage and current sources are drives like
  ports, so a bias network in the field is a joint run of a DC source and
  an RF port. A [diode's own bias](diodes.md#why-on-the-diode) stays the
  simpler choice when one operating point is all that is needed.

## Results

- Outputs and diagnostics of a joint run have `terminal: null`.
- **Port waves** (`active_s_parameters`), for each S-parameter output:
  `terminals` (the listed port modes), `reference_impedances`,
  `frequencies`, the F-parameters `incident` and `outgoing` (complex,
  `[frequency, terminal]`, √(W/m²) in 1D), `driven` (the indices of the
  driven terminals), and their `values` and `impedances` (complex,
  `[frequency, driven]`). Each port's V and I come from its waves against
  its own wave impedance η, V = √η(a + b) and I = (a − b)/√η. The waves are
  then referred to its reference impedance R: (V ± R I)/(2√R). A port
  terminated in η but referred to R ≠ η thus has an incident wave even
  when it is not driven. A drive of amplitude 0 counts as not driven.
- The **energy balance** counts what every drive brings in: ½|a|² per wave
  and ½ Re(V I\*) per source, each divided by the reference signal's
  spectrum. Its efficiencies count the driven ports' exits together as
  what came back.
- The **port signals** and **excitation** diagnostics name one drive's
  arrays as before (`incident`, `amplitude`, `spectrum`) and add the
  terminal for several (`incident.e0m0`, `incident.e1m1`).

## In the 1D FDTD

Drives may lie at any polarization: a run holds a second axis, across
the first drive's, when one needs it ([two polarizations](two-polarizations.md)).
Each drive drives both axes, by the cosine and sine of its angle to the
first. Each plane
corrects its own cells; the elements take every driven sheet's source.
The run lasts until the latest drive's signal has ended, plus the usual
decay.

## Tests

- Two ports around a slab: the joint run's probe spectrum equals the sum
  of the two single runs, the second scaled by ½ and delayed by 0.2 ns.
  The balance takes in ½(1 + ¼) and closes.
- With a diode between two strong waves, the joint run differs from the
  sum of the single runs; without it, it does not.
- A voltage and a current source driven together close the balance per
  frequency and in total.
- Ports across each other fail the run; a port at 180° equals one at 0°
  with amplitude −1.
- The model's checks, the delay's unit, the missing capability, and the
  references that block deletion.
- Active S-parameters of a joint run with p2 at −½ and 0.2 ns later equal
  Σⱼ Sᵢⱼaⱼ/aᵢ from the single runs' S-matrix, and their impedances give
  them back. With p1 referred to 50 Ω its active impedance is unchanged
  and its S follows from it.
- F-parameters: with p1 alone at amplitude 2 and p2 listed, a₁ = 2, a₂ = 0
  and b is twice the S-matrix's first column; with both driven, a is the drive
  vector and b = S a.

## Combining runs

A finished job that solved its terminals one at a time can also be
**combined** after the fact: a new job sums its runs, each scaled by a
drive's amplitude and delayed by its delay. In a linear, time-invariant
structure this equals the joint run, without solving again; any number of
drive sets can be tried on one job. The API is in
[Jobs](../jobs.md#combining-runs).

### What other tools do

- **CST** "Combine Results" (post-processing of the Time Domain solver,
  and a task in Design Studio): amplitudes and phases or time shifts per
  port mode over sequential results; a monitor selection says which field
  monitors are combined; port signals, S-parameters' active forms, field
  monitors and farfields follow. Its power definitions (stimulated,
  accepted, outgoing) come from the combined port signals. It is a step on
  the project, overwritten by the next combination.
- **HFSS** "Edit Sources" sets magnitudes and phases of solved ports for
  field post-processing; one active set at a time.
- **openEMS** and **Meep** leave it to the user's scripts.

### Where we differ

- A combination is a **job**, not a state of the project: it keeps its
  drives and its source job, several can sit side by side, and a rerun
  recomputes it. Its results look like a joint run's (`terminal: null`),
  so every result view works unchanged.
- The drives are the **same form as a joint setup's** and are checked by
  the same code (on a copy of the snapshot with a temporary joint setup),
  so their issues read the same.
- **Linearity is checked**, not assumed: time-varying materials and diodes
  refuse the combination. CST leaves that to the user.
- Instead of a monitor selection, **everything linear is combined** and the
  rest is named in the results' `warnings`. Combining every monitor costs
  little in 1D; a selection can come with 3D.

### The math

With drive j's amplitude Aⱼ, delay τⱼ and signal spectrum Gⱼ, and the
reference signal's spectrum G<sub>ref</sub>, each run's normalized spectra
are weighted by

c<sub>j</sub>(f) = A<sub>j</sub> e<sup>−j2πfτ<sub>j</sub></sup> G<sub>j</sub>(f) / G<sub>ref</sub>(f),

which is exactly what a joint run's spectra divided by the reference signal
are. The signal spectra are transformed from the signals sampled at 40
points per period of the highest frequency; a drive on the reference
signal has the ratio 1 exactly.

- **Probes**: the time series are summed, each delayed by linear
  interpolation and zero outside its run; the spectra by c<sub>j</sub>; the
  band's absolute spectra by A<sub>j</sub> e<sup>−j2πfτ<sub>j</sub></sup>
  alone. A conversion (a time-varying result) is dropped.
- **Frequency monitors**: E, H and current density by c<sub>j</sub> at the
  monitor's frequency.
- **S-parameters**: incident waves a<sub>j</sub> = c<sub>j</sub> on the
  driven port modes, b = S a with S referred back to each port's own wave
  impedance, then the same F-parameters, active S-parameters and active
  impedances as a joint run's. A drive that is not a port (a plane wave or
  a source) leaves them out, since its waves at the ports are not in the
  S-matrix.
- **Left out**, with a warning: power flow monitors and energy balances
  (quadratic in the fields; a sum of runs is not the run of a sum), and
  time monitors (sampled too sparsely to delay).

The test combines two port runs, one on a Ricker pulse with amplitude −½
and 0.2 ns delay, and compares them with the joint run: the probe's
spectrum, its time series, the E monitor and the F-parameters agree to
0.3 % (2 % for the interpolated time series).

## Later

- Time monitors and energy balances of a combination, by keeping the runs'
  fields.
- A monitor selection, for 3D.
- Two polarizations in one 1D run (two independent field sets).
